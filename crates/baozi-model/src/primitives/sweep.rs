//! Rotation-minimizing profile sweeps with directional miter joints.

use baozi_core::CancellationToken;

use crate::ModelError;
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::material::{MaterialSlotId, PlanarUvBasis};
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::PolyMesh;
use crate::path::{Path3D, perpendicular, segment};
use crate::profile::Profile2D;
use crate::recipe::PathSpec;

use super::{invalid_primitive, sections::SectionMesh};

mod scale_curve;

enum SweepScale<'a> {
    End(Option<f64>),
    Stations(&'a [f64]),
}

struct Frame {
    tangent: Vec3D,
    normal: Vec3D,
    bend: Vec3D,
    miter: f64,
    distance: f64,
}

impl Frame {
    fn basis(&self, origin: Vec3D) -> PlanarUvBasis {
        PlanarUvBasis {
            origin,
            u_axis: self.normal,
            v_axis: cross(self.tangent, self.normal),
            texels_per_meter: 1.0,
        }
    }
}

fn reflect(vector: Vec3D, unit: Vec3D) -> Vec3D {
    sub(vector, mul_scalar(unit, 2.0 * dot(unit, vector)))
}

// Wang et al.'s two reflections. Normalizing the chord before reflection
// removes its squared length from the denominator. The second mirror is a
// difference of unit tangents, so its degeneracy threshold is dimensionless.
fn transport(from: &Frame, chord: Vec3D, next_t: Vec3D) -> Result<Vec3D, ModelError> {
    let reflected = reflect(from.normal, chord);
    let mirror = sub(next_t, reflect(from.tangent, chord));
    let n = if length(mirror) > 32.0 * f64::EPSILON {
        reflect(reflected, normalize(mirror).unwrap())
    } else {
        reflected
    };
    perpendicular(next_t, n)
}

fn frames(path: &Path3D, control: CsgControl<'_>) -> Result<(Vec<Frame>, f64), ModelError> {
    let r = path.points.len();
    let q = r - usize::from(!path.closed);
    let mut chords = Vec::with_capacity(q);
    for i in 0..q {
        control.check()?;
        chords.push(segment(path.points[i], path.points[(i + 1) % r])?);
    }
    let mut frames: Vec<Frame> = Vec::with_capacity(r);
    let mut distance = 0.0;
    for i in 0..r {
        control.check()?;
        let incoming_index = if path.closed {
            (i + q - 1) % q
        } else {
            i.saturating_sub(1)
        };
        let incoming = chords[incoming_index].0;
        let outgoing = chords[i.min(q - 1)].0;
        let cosine = dot(incoming, outgoing).clamp(-1.0, 1.0);
        if cosine < -0.5 - 8.0 * f64::EPSILON {
            return Err(invalid_primitive(
                "sweep joint exceeds the 120-degree miter limit",
            ));
        }
        let tangent = normalize(add(incoming, outgoing)).unwrap();
        let miter = (2.0 / (1.0 + cosine)).sqrt().min(2.0);
        let bend = normalize(sub(outgoing, incoming)).unwrap_or([0.0; 3]);
        let normal = if let Some(prev) = frames.last() {
            transport(prev, incoming, tangent)?
        } else {
            let hint = path.up_hint.unwrap_or_else(|| {
                let mut axis = 0;
                for j in 1..3 {
                    if tangent[j].abs() < tangent[axis].abs() {
                        axis = j;
                    }
                }
                let mut hint = [0.0; 3];
                hint[axis] = 1.0;
                hint
            });
            perpendicular(tangent, hint)?
        };
        frames.push(Frame {
            tangent,
            normal,
            bend,
            miter,
            distance,
        });
        if let Some((_, len)) = chords.get(i) {
            distance += len;
        }
    }
    if !distance.is_finite() || !path.twist_deg.is_finite() {
        return Err(invalid_primitive("path length and twist must be finite"));
    }
    let mut twist = path.twist_deg.to_radians();
    if path.closed {
        let turns = (path.twist_deg / 360.0).round();
        if (path.twist_deg - turns * 360.0).abs() > 1e-9 || turns.abs() > 64.0 {
            return Err(invalid_primitive(
                "closed sweep twist must be an integer number of turns (at most 64)",
            ));
        }
        let start = &frames[0];
        let end = transport(&frames[r - 1], chords[q - 1].0, start.tangent)?;
        let mismatch = dot(start.tangent, cross(start.normal, end)).atan2(dot(start.normal, end));
        twist = turns * std::f64::consts::TAU - mismatch;
    }
    for (i, frame) in frames.iter_mut().enumerate() {
        control.check()?;
        if let Some((_, len)) = chords.get(i) {
            let fraction = len / distance;
            if twist.abs().max(path.twist_deg.to_radians().abs()) * fraction
                > std::f64::consts::FRAC_PI_4 + 1e-12
            {
                return Err(invalid_primitive(
                    "sweep twist exceeds 45 degrees per segment",
                ));
            }
        }
        let (sin, cos) = (twist * (frame.distance / distance)).sin_cos();
        frame.normal = add(
            mul_scalar(frame.normal, cos),
            mul_scalar(cross(frame.tangent, frame.normal), sin),
        );
    }
    Ok((frames, distance))
}

/// Sweeps a metric profile along a rotation-minimizing frame. Open paths can taper
/// to a positive final scale. Closed paths weld both seams and accept whole turns.
/// Sweep joints may turn at most 120 degrees.
pub fn make_sweep(
    profile: &Profile2D,
    path: &Path3D,
    scale_end: Option<f64>,
    material: MaterialSlotId,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    PolyMesh::sweep_stations(
        profile,
        path,
        SweepScale::End(scale_end),
        material,
        ledger,
        CsgControl {
            cancel,
            deadline: None,
        },
    )
}

impl PolyMesh {
    pub(crate) fn make_sweep_with_control(
        profile: &Profile2D,
        path: &PathSpec,
        scale_end: Option<f64>,
        profile_scale_curve: Option<&[[f64; 2]]>,
        material: MaterialSlotId,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        if scale_end.is_some() && profile_scale_curve.is_some() {
            return Err(invalid_primitive(
                "scale_end and profile_scale_curve are mutually exclusive",
            ));
        }
        let uniform_stations = matches!(path, PathSpec::Arc { .. });
        let path = path.sample(ledger, control)?;
        if let Some(curve) = profile_scale_curve {
            let (path, scales) =
                scale_curve::insert_knots(&path, curve, uniform_stations, ledger, control)?;
            Self::sweep_stations(
                profile,
                &path,
                SweepScale::Stations(&scales),
                material,
                ledger,
                control,
            )
        } else {
            Self::sweep_stations(
                profile,
                &path,
                SweepScale::End(scale_end),
                material,
                ledger,
                control,
            )
        }
    }

    fn sweep_stations(
        profile: &Profile2D,
        path: &Path3D,
        scales: SweepScale<'_>,
        material: MaterialSlotId,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        if let SweepScale::End(Some(scale)) = scales
            && (path.closed || !scale.is_finite() || scale <= 0.0)
        {
            return Err(invalid_primitive(
                "end scale requires an open sweep and a positive finite value",
            ));
        }
        let mut m = profile.outer.len();
        for hole in &profile.holes {
            control.check()?;
            if hole.len() < 3 {
                return Err(invalid_primitive("hole needs at least three vertices"));
            }
            m = m.checked_add(hole.len()).ok_or_else(overflow)?;
        }
        let r = path.points.len();
        ledger.charge_work(product(m, m)?)?;
        let mut mesh = SectionMesh::new(m, profile.holes.len(), r, path.closed, material, ledger)?;
        let tri = profile.triangulate_with_control(control)?;
        let (frames, total) = frames(path, control)?;
        for (i, frame) in frames.iter().enumerate() {
            let basis = frame.basis(path.points[i]);
            let scale = match scales {
                SweepScale::End(scale_end) => {
                    let t = frame.distance / total;
                    (1.0 - t) + t * scale_end.unwrap_or(1.0)
                }
                SweepScale::Stations(scales) => scales[i],
            };
            for &[x, y] in &tri.positions {
                control.check()?;
                let offset = add(
                    mul_scalar(basis.u_axis, x * scale),
                    mul_scalar(basis.v_axis, y * scale),
                );
                let miter = mul_scalar(frame.bend, (frame.miter - 1.0) * dot(offset, frame.bend));
                mesh.push(add(path.points[i], add(offset, miter)));
            }
        }
        let mut base = 0;
        for (loop_index, ring) in std::iter::once(&profile.outer)
            .chain(&profile.holes)
            .enumerate()
        {
            let mut u = 0.0;
            for (j, &p) in ring.iter().enumerate() {
                let k = (j + 1) % ring.len();
                let next_u = u + (ring[k][0] - p[0]).hypot(ring[k][1] - p[1]);
                for i in 0..r - usize::from(!path.closed) {
                    control.check()?;
                    let next = (i + 1) % r;
                    let a = i * m + base;
                    let b = next * m + base;
                    let axis = sub(path.points[next], path.points[i]);
                    if dot(sub(mesh.point(b + j), mesh.point(a + j)), axis) <= 0.0 {
                        return Err(invalid_primitive(
                            "miter setbacks consume the sweep segment",
                        ));
                    }
                    let v = frames[i].distance;
                    let next_v = if next == 0 {
                        total
                    } else {
                        frames[next].distance
                    };
                    mesh.quad(
                        [a + j, a + k, b + k, b + j],
                        [[u, v], [next_u, v], [next_u, next_v], [u, next_v]],
                        "sweep_side",
                        loop_index != 0,
                    )?;
                }
                u = next_u;
            }
            base += ring.len();
        }
        if !path.closed {
            for (i, tag) in [(0, "sweep_cap_start"), (r - 1, "sweep_cap_end")] {
                mesh.cap(
                    i * m,
                    &tri.triangles,
                    frames[i].basis(path.points[i]),
                    i == 0,
                    tag,
                    control,
                )?;
            }
        }
        mesh.finish(false, ledger, control)
    }
}
