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
use scale_curve::ScaleStations;

mod scale_curve;

enum SweepScale<'a> {
    End(Option<f64>),
    Stations(&'a ScaleStations),
}

struct Frame {
    tangent: Vec3D,
    normal: Vec3D,
    bend: Vec3D,
    miter: f64,
    miter_room: f64,
    distance: f64,
}

struct Ring {
    point: Vec3D,
    axes: [Vec3D; 2],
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

    fn axes(&self, radius: f64) -> [Vec3D; 2] {
        let stretch = if radius == 0.0 {
            self.miter
        } else {
            self.miter.min(self.miter_room / radius)
        };
        [self.normal, cross(self.tangent, self.normal)].map(|axis| {
            add(
                axis,
                mul_scalar(self.bend, (stretch - 1.0) * dot(axis, self.bend)),
            )
        })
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

fn frames(
    path: &Path3D,
    smooth: bool,
    control: CsgControl<'_>,
) -> Result<(Vec<Frame>, f64), ModelError> {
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
        if !smooth && cosine < -0.5 - 8.0 * f64::EPSILON {
            return Err(invalid_primitive(
                "sweep joint exceeds the 120-degree miter limit",
            ));
        }
        let tangent = normalize(add(incoming, outgoing))
            .ok_or_else(|| invalid_primitive("sweep reverses direction at a station"))?;
        let miter = (2.0 / (1.0 + cosine)).sqrt().min(2.0);
        let bend = normalize(sub(outgoing, incoming)).unwrap_or([0.0; 3]);
        // Leave a positive interval between rings even if an acute section's
        // ideal miter would span most of the shorter adjacent chord.
        let miter_room = if smooth && cosine < 1.0 {
            let chord = chords[incoming_index].1.min(chords[i.min(q - 1)].1);
            0.49 * chord / dot(bend, outgoing).abs().max(dot(bend, incoming).abs())
        } else {
            f64::INFINITY
        };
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
            miter_room,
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

fn rings(
    path: &Path3D,
    frames: &[Frame],
    total: f64,
    scale: SweepScale<'_>,
    radius: f64,
    control: CsgControl<'_>,
) -> Result<Vec<Ring>, ModelError> {
    let (sampled, inserted) = match scale {
        SweepScale::Stations(scales) => (scales.sampled.as_slice(), scales.inserted.as_slice()),
        SweepScale::End(_) => (&[][..], &[][..]),
    };
    let mut sampled_rings = Vec::with_capacity(frames.len());
    for (i, frame) in frames.iter().enumerate() {
        control.check()?;
        let scale = match scale {
            SweepScale::Stations(_) => sampled[i],
            SweepScale::End(end) => {
                let t = frame.distance / total;
                1.0 - t + t * end.unwrap_or(1.0)
            }
        };
        sampled_rings.push((frame.axes(radius * scale), scale));
    }
    let mut rings = Vec::with_capacity(frames.len() + inserted.len());
    let mut knots = inserted.iter().peekable();
    for (i, frame) in frames.iter().enumerate() {
        control.check()?;
        let (axes, scale) = sampled_rings[i];
        let point = path.points[i];
        let scaled = axes.map(|axis| mul_scalar(axis, scale));
        rings.push(Ring {
            point,
            axes: scaled,
            distance: frame.distance,
        });
        if knots.peek().is_none_or(|knot| knot.span != i) {
            continue;
        }
        let next = (i + 1) % frames.len();
        let chord = sub(path.points[next], point);
        let (direction, distance) = segment(point, path.points[next])?;
        let (end_axes, end_scale) = sampled_rings[next];
        while let Some(knot) = knots.next_if(|knot| knot.span == i) {
            control.check()?;
            let t = knot.fraction;
            let axes = std::array::from_fn(|axis| {
                let offset = mul_scalar(
                    add(
                        mul_scalar(axes[axis], 1.0 - t),
                        mul_scalar(end_axes[axis], t),
                    ),
                    knot.scale,
                );
                // Vary the profile across the chord at the authored scale, while
                // smoothly blending the endpoints' axial setbacks through the span.
                let axial = (1.0 - t) * dot(scaled[axis], direction)
                    + t * end_scale * dot(end_axes[axis], direction);
                add(
                    offset,
                    mul_scalar(direction, axial - dot(offset, direction)),
                )
            });
            rings.push(Ring {
                point: add(point, mul_scalar(chord, t)),
                axes,
                distance: frame.distance + t * distance,
            });
        }
    }
    Ok(rings)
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
        false,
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
        let smooth = matches!(
            path,
            PathSpec::Arc { .. } | PathSpec::CatmullRom { .. } | PathSpec::CubicBezier { .. }
        ) || matches!(path, PathSpec::Polyline3d { bend_radius_m, .. } if *bend_radius_m > 0.0);
        let path = path.sample(ledger, control)?;
        if let Some(curve) = profile_scale_curve {
            let scales =
                scale_curve::insert_knots(&path, curve, uniform_stations, ledger, control)?;
            Self::sweep_stations(
                profile,
                &path,
                SweepScale::Stations(&scales),
                smooth,
                material,
                ledger,
                control,
            )
        } else {
            Self::sweep_stations(
                profile,
                &path,
                SweepScale::End(scale_end),
                smooth,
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
        smooth: bool,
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
        let r = path.points.len()
            + match &scales {
                SweepScale::Stations(stations) => stations.inserted.len(),
                SweepScale::End(_) => 0,
            };
        ledger.charge_work(product(m, m)?)?;
        let mut mesh = SectionMesh::new(m, profile.holes.len(), r, path.closed, material, ledger)?;
        let tri = profile.triangulate_with_control(control)?;
        let (frames, total) = frames(path, smooth, control)?;
        let radius = tri
            .positions
            .iter()
            .map(|&[x, y]| x.hypot(y))
            .fold(0.0, f64::max);
        let rings = rings(path, &frames, total, scales, radius, control)?;
        for ring in &rings {
            for &[x, y] in &tri.positions {
                control.check()?;
                let [u, v] = ring.axes;
                mesh.push(add(ring.point, add(mul_scalar(u, x), mul_scalar(v, y))));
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
                    let axis = sub(rings[next].point, rings[i].point);
                    if dot(sub(mesh.point(b + j), mesh.point(a + j)), axis) <= 0.0 {
                        return Err(invalid_primitive(
                            "miter setbacks consume the sweep segment",
                        ));
                    }
                    let v = rings[i].distance;
                    let next_v = if next == 0 {
                        total
                    } else {
                        rings[next].distance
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
            for (i, sample, tag) in [
                (0, 0, "sweep_cap_start"),
                (r - 1, frames.len() - 1, "sweep_cap_end"),
            ] {
                mesh.cap(
                    i * m,
                    &tri.triangles,
                    frames[sample].basis(path.points[sample]),
                    i == 0,
                    tag,
                    control,
                )?;
            }
        }
        mesh.finish(false, ledger, control)
    }
}
