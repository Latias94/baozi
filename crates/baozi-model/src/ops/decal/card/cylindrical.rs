use super::{CardTriangle, Vertex, append_fan, clip_plane, clip_polygon, split_pinched_fans};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, add, dot, is_finite, mul_scalar, sub};
use crate::mesh::PolyMesh;
use crate::ops::decal::projection::Projection;
use crate::ops::invalid;
use crate::ops::surface_atlas::{buffer, surface_triangles};

// In each small angular interval an annulus becomes two tangent clipping planes.
// The radial offset at an interval edge is at most sec(2.5°) - 1 of either radius.
const MAX_WEDGE_DEGREES: f64 = 5.0;

struct Frame {
    origin: Vec3D,
    zero: Vec3D,
    axis: Vec3D,
    tangent: Vec3D,
}

impl Frame {
    fn local(&self, position: Vec3D) -> Vec3D {
        let p = sub(position, self.origin);
        [dot(self.zero, p), dot(self.axis, p), dot(self.tangent, p)]
    }

    fn outward(&self, position: Vec3D) -> Vec3D {
        let [x, _, z] = self.local(position);
        let radius = x.hypot(z);
        if radius == 0.0 {
            self.zero
        } else {
            add(
                mul_scalar(self.zero, x / radius),
                mul_scalar(self.tangent, z / radius),
            )
        }
    }
}

pub(super) fn clip(
    projection: &Projection,
    mesh: &PolyMesh,
    selected: &[bool],
    lift: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<CardTriangle>, ModelError> {
    let Projection::Cylindrical {
        origin,
        axis,
        zero,
        tangent,
        angle,
        height,
        min_radius,
        max_radius,
        front_only,
    } = *projection
    else {
        unreachable!("cylindrical card projection");
    };
    let frame = Frame {
        origin,
        zero,
        axis,
        tangent,
    };
    let triangles = surface_triangles(mesh, Some(selected), ledger, control)?;
    let count = (angle / MAX_WEDGE_DEGREES).ceil().max(1.0) as usize;
    let span = angle.to_radians();
    let step = span / count as f64;
    if step == 0.0 {
        return Err(invalid(
            "mesh_card projector angle exceeds finite precision",
        ));
    }
    ledger.charge_work(product(triangles.len(), count * 40 + 24)?)?;
    let mut boundaries = buffer(count + 1, ledger)?;
    for i in 0..=count {
        let angle = -0.5 * span + i as f64 * step;
        let (sin, cos) = if span == std::f64::consts::TAU && (i == 0 || i == count) {
            (0.0, -1.0)
        } else {
            angle.sin_cos()
        };
        boundaries.push([-sin, 0.0, cos]);
    }
    let mut clipped = Vec::new();
    let mut polygon = buffer(10, ledger)?;
    let mut scratch = buffer(10, ledger)?;
    let mut axial = buffer(6, ledger)?;
    for tri in triangles {
        control.check()?;
        polygon.clear();
        for position in tri.positions {
            let mut projected = frame.local(position);
            projected[1] /= height;
            if !is_finite(projected) {
                return Err(invalid(
                    "mesh_card projector coordinates exceed finite precision",
                ));
            }
            polygon.push(Vertex {
                position,
                projected,
            });
        }
        clip_plane(&polygon, &mut scratch, 1, -0.5, true);
        clip_plane(&scratch, &mut axial, 1, 0.5, false);
        let outward = [dot(tri.normal, zero), 0.0, dot(tri.normal, tangent)];
        if front_only {
            if axial
                .iter()
                .all(|vertex| dot(outward, vertex.projected) <= 0.0)
            {
                continue;
            }
            clip_polygon(&axial, &mut polygon, 0.0, true, |p| dot(outward, p), |_| {});
            std::mem::swap(&mut axial, &mut polygon);
        }
        if axial.len() < 3 {
            continue;
        }
        for (i, edges) in boundaries.windows(2).enumerate() {
            control.check()?;
            let mid = -0.5 * span + (i as f64 + 0.5) * step;
            let (sin, cos) = mid.sin_cos();
            let depth = [cos, 0.0, sin];
            clip_polygon(
                &axial,
                &mut scratch,
                0.0,
                true,
                |p| dot(edges[0], p),
                |_| {},
            );
            clip_polygon(
                &scratch,
                &mut polygon,
                0.0,
                false,
                |p| dot(edges[1], p),
                |_| {},
            );
            clip_polygon(
                &polygon,
                &mut scratch,
                min_radius,
                true,
                |p| dot(depth, p),
                |_| {},
            );
            clip_polygon(
                &scratch,
                &mut polygon,
                max_radius,
                false,
                |p| dot(depth, p),
                |_| {},
            );
            for vertex in &mut polygon {
                let [x, y, z] = vertex.projected;
                let angle = z.atan2(x);
                let relative = angle - mid;
                let local = if relative.abs() > std::f64::consts::PI {
                    relative - relative.signum() * std::f64::consts::TAU
                } else {
                    relative
                };
                vertex.projected = [
                    (i as f64 + 0.5 + (local / step).clamp(-0.5, 0.5)) / count as f64,
                    y + 0.5,
                    0.0,
                ];
            }
            append_fan(
                &polygon,
                tri.normal,
                |vertex| {
                    add(
                        vertex.position,
                        mul_scalar(frame.outward(vertex.position), lift),
                    )
                },
                &mut clipped,
                ledger,
            )?;
        }
    }
    split_pinched_fans(&mut clipped, |point| frame.outward(point), ledger, control)?;
    Ok(clipped)
}
