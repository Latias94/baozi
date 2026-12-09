//! Multi-section lofts with corner-preserving sampling and cyclic correspondence.

use baozi_core::CancellationToken;
use serde::{Deserialize, Serialize};

use crate::ModelError;
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::material::{MaterialSlotId, PlanarUvBasis};
use crate::math::{
    Vec3D, det3, dot, invert_affine, length, normalize, sub, transform_point, transform_vec, trs,
};
use crate::mesh::PolyMesh;
use crate::profile::{Profile2D, TriangulationScratch, triangulate_loops};
use crate::recipe::{TransformDef, UpAxis};

use super::{invalid_primitive, sections::SectionMesh};

/// A sketch on the plane perpendicular to the recipe's up axis, placed by a
/// scale, fixed-axis XYZ rotation, and translation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoftSection {
    /// Counterclockwise outer profile. Loft sections must be hole-free.
    pub profile: Profile2D,
    /// Placement in the common modeling coordinate system.
    #[serde(default)]
    pub transform: TransformDef,
    /// Preferred starting vertex in the final, optionally resampled loop.
    /// Consecutive explicit indices directly specify their correspondence.
    #[serde(default)]
    pub seam_index: Option<usize>,
}

struct Ring {
    points: Vec<Vec3D>,
    sketch: Vec<[f64; 2]>,
    authored: Vec<bool>,
    basis: PlanarUvBasis,
    seam: Option<usize>,
}

fn samples(
    points: &[[f64; 2]],
    n: usize,
    scale: [f64; 2],
    control: CsgControl<'_>,
    authored: &mut Vec<bool>,
) -> Result<Vec<[f64; 2]>, ModelError> {
    if points.len() == n {
        return Ok(points.to_vec());
    }
    let lengths: Vec<_> = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| ((b[0] - a[0]) * scale[0]).hypot((b[1] - a[1]) * scale[1]))
        .collect();
    let mut result = Vec::with_capacity(n);
    let interpolate = |edge: usize, t: f64| {
        let a = points[edge];
        let b = points[(edge + 1) % points.len()];
        std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * t)
    };
    if points.len() > n {
        let perimeter: f64 = lengths.iter().sum();
        let mut edge = 0;
        let mut start = 0.0;
        for j in 0..n {
            control.check()?;
            let station = perimeter * (j as f64 / n as f64);
            while edge + 1 < points.len() && station >= start + lengths[edge] {
                start += lengths[edge];
                edge += 1;
            }
            result.push(interpolate(edge, (station - start) / lengths[edge]));
        }
        return Ok(result);
    }

    // When increasing the count, keep authored corners and split the longest remaining subedge.
    authored.resize(n, true);
    let mut counts = vec![1; points.len()];
    for _ in points.len()..n {
        control.check()?;
        let mut longest = 0;
        for j in 1..counts.len() {
            if lengths[j] / counts[j] as f64 > lengths[longest] / counts[longest] as f64 {
                longest = j;
            }
        }
        counts[longest] += 1;
    }
    for (i, count) in counts.into_iter().enumerate() {
        control.check()?;
        result.push(points[i]);
        for k in 1..count {
            authored[result.len()] = false;
            result.push(interpolate(i, k as f64 / count as f64));
        }
    }
    Ok(result)
}

impl Ring {
    fn new(
        s: &LoftSection,
        n: usize,
        up_axis: UpAxis,
        ledger: &ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        s.profile.validate_with_control(ledger.budget(), control)?;
        let t = s.transform;
        let mat = trs(t.translate, t.rotate_deg, t.scale);
        invert_affine(&mat)?;
        if det3(&mat) <= 0.0 {
            return Err(invalid_primitive(
                "loft section requires a positive determinant",
            ));
        }
        let mut authored = Vec::with_capacity(n);
        let v_index = if up_axis == UpAxis::PosZ { 1 } else { 2 };
        let mut v_axis = [0.0; 3];
        v_axis[v_index] = 1.0;
        let sketch = samples(
            &s.profile.outer,
            n,
            [t.scale[0], t.scale[v_index]],
            control,
            &mut authored,
        )?;
        let basis = PlanarUvBasis {
            origin: t.translate,
            u_axis: normalize(transform_vec(&mat, [1.0, 0.0, 0.0])).unwrap(),
            v_axis: normalize(transform_vec(&mat, v_axis)).unwrap(),
            texels_per_meter: 1.0,
        };
        let mut points = Vec::with_capacity(n);
        let mut projected = Vec::with_capacity(n);
        for &[x, v] in &sketch {
            control.check()?;
            let mut local = [x, 0.0, 0.0];
            local[v_index] = v;
            let p = transform_point(&mat, local);
            points.push(p);
            let d = sub(p, points[0]);
            projected.push([dot(d, basis.u_axis), dot(d, basis.v_axis)]);
        }
        // Validate the realized coordinates as well: a large translation can
        // collapse a sound local sketch, even under an invertible transform.
        Profile2D {
            outer: projected,
            holes: Vec::new(),
        }
        .validate_with_control(ledger.budget(), control)?;
        Ok(Self {
            points,
            sketch,
            authored,
            basis,
            seam: s.seam_index,
        })
    }

    fn shift_to(&self, next: &Ring, control: CsgControl<'_>) -> Result<usize, ModelError> {
        let n = self.points.len();
        if let (Some(a), Some(b)) = (self.seam, next.seam) {
            return Ok((b + n - a) % n);
        }
        let mut best = 0;
        let mut best_cost = f64::INFINITY;
        for shift in 0..n {
            control.check()?;
            let mut cost = 0.0;
            for (j, &a) in self.points.iter().enumerate() {
                if j % 256 == 0 {
                    control.check()?;
                }
                // Removing a constant translation changes every cyclic sum by the
                // same amount and keeps a large inter-section gap out of the cost.
                let d = sub(
                    sub(a, self.points[0]),
                    sub(next.points[(j + shift) % n], next.points[0]),
                );
                cost += dot(d, d);
            }
            if cost < best_cost {
                best = shift;
                best_cost = cost;
            }
        }
        if !best_cost.is_finite() {
            return Err(invalid_primitive("non-finite loft alignment cost"));
        }
        Ok(best)
    }
}

/// Connects XZ profile sections with welded quads. Upsampling retains the original corners.
/// Downsampling samples at equal intervals along the placed perimeter. Without two explicit
/// seams a link uses minimum squared world-space distance.
/// Side UVs measure distance around each section and along each matched vertex rail.
pub fn make_loft(
    sections: &[LoftSection],
    closed: bool,
    resample_segments: Option<u32>,
    material: MaterialSlotId,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    PolyMesh::make_loft_with_control(
        sections,
        closed,
        resample_segments,
        UpAxis::PosY,
        material,
        ledger,
        CsgControl {
            cancel,
            deadline: None,
        },
    )
}

pub(crate) fn loft_sample_count(
    sections: &[LoftSection],
    closed: bool,
    resample_segments: Option<u32>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<usize, ModelError> {
    if sections.len() < 2 + usize::from(closed) {
        return Err(invalid_primitive("too few loft sections"));
    }
    let n = resample_segments.map_or(sections[0].profile.outer.len(), |n| n as usize);
    if let Some(n) = resample_segments {
        ledger.check_segments(n)?;
    }
    ledger.charge_work(sections.len())?;
    for section in sections {
        control.check()?;
        if !section.profile.holes.is_empty() {
            return Err(invalid_primitive("loft sections cannot contain holes"));
        }
        if n < 3 || (resample_segments.is_none() && section.profile.outer.len() != n) {
            return Err(invalid_primitive(
                "loft sections require at least three samples and equal ring sizes without resampling",
            ));
        }
        if section.seam_index.is_some_and(|i| i >= n) {
            return Err(invalid_primitive("loft seam index out of range"));
        }
    }
    Ok(n)
}

impl PolyMesh {
    pub(crate) fn make_loft_with_control(
        sections: &[LoftSection],
        closed: bool,
        resample_segments: Option<u32>,
        up_axis: UpAxis,
        material: MaterialSlotId,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        let r = sections.len();
        let n = loft_sample_count(sections, closed, resample_segments, ledger, control)?;
        for s in sections {
            control.check()?;
            let m = s.profile.outer.len();
            ledger.charge_work(product(m, m)?)?;
        }
        let square_work = product(r, product(n, n)?)?;
        // Realized profile validation, sample allocation, and shift comparisons.
        ledger.charge_work(product(3, square_work)?)?;
        let mut mesh = SectionMesh::new(n, 0, r, closed, material, ledger)?;
        let mut rings = Vec::with_capacity(r);
        for s in sections {
            control.check()?;
            rings.push(Ring::new(s, n, up_axis, ledger, control)?);
        }
        let links = r - usize::from(!closed);
        let mut offsets = vec![0; r];
        for i in 0..links {
            let next = (i + 1) % r;
            let shift = rings[i].shift_to(&rings[next], control)?;
            let offset = (offsets[i] + shift) % n;
            if next == 0 && offset != 0 {
                return Err(invalid_primitive(
                    "closed loft correspondences do not return to the starting seam",
                ));
            }
            offsets[next] = offset;
        }
        // Anchor the UV seam at the first supplied index even when earlier links are automatic.
        let anchor = rings
            .iter()
            .enumerate()
            .find_map(|(i, ring)| ring.seam.map(|s| (s + n - offsets[i]) % n))
            .unwrap_or(0);
        let mut us = Vec::with_capacity(r);
        for (ring, offset) in rings.iter_mut().zip(offsets) {
            let shift = (anchor + offset) % n;
            ring.points.rotate_left(shift);
            ring.sketch.rotate_left(shift);
            if !ring.authored.is_empty() {
                ring.authored.rotate_left(shift);
            }
            let mut u = vec![0.0; n + 1];
            for (j, &p) in ring.points.iter().enumerate() {
                control.check()?;
                mesh.push(p);
                u[j + 1] = u[j] + length(sub(ring.points[(j + 1) % n], p));
            }
            us.push(u);
        }
        let mut v = vec![0.0; n];
        let mut next_v = vec![0.0; n];
        for i in 0..links {
            let next = (i + 1) % r;
            for j in 0..n {
                control.check()?;
                next_v[j] = v[j] + length(sub(rings[next].points[j], rings[i].points[j]));
            }
            for j in 0..n {
                control.check()?;
                let k = (j + 1) % n;
                mesh.quad(
                    [i * n + j, i * n + k, next * n + k, next * n + j],
                    [
                        [us[i][j], v[j]],
                        [us[i][j + 1], v[k]],
                        [us[next][j + 1], next_v[k]],
                        [us[next][j], next_v[j]],
                    ],
                    "loft_side",
                    false,
                )?;
            }
            std::mem::swap(&mut v, &mut next_v);
        }
        if !closed {
            let mut scratch = TriangulationScratch::default();
            for (i, tag) in [(0, "loft_cap_start"), (r - 1, "loft_cap_end")] {
                control.check()?;
                let ring = &rings[i];
                let unsampled;
                let triangles = if ring.authored.is_empty() {
                    unsampled = triangulate_loops(&ring.sketch, &[]).map_err(invalid_primitive)?;
                    &unsampled
                } else {
                    scratch.triangulate_sampled_ring(
                        &ring.sketch,
                        &ring.authored,
                        control,
                        invalid_primitive,
                    )?
                };
                mesh.cap(i * n, triangles, ring.basis, i == 0, tag, control)?;
            }
        }
        mesh.finish(true, ledger, control)
    }
}
