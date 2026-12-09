use super::{
    Frame, Hull, Plane, TOLERANCE, bounds, encloses, invalid, precision, tetrahedron_faces,
};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, add, canonical_float, cross, dot, is_finite, mul_scalar, sub};

pub(super) fn bounds_hull(
    points: &[Vec3D],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Hull, ModelError> {
    let bounds = bounds(points, ledger, control)?;
    let min = bounds.min.map(|value| {
        let rounded = value as f32;
        f64::from(if f64::from(rounded) > value {
            rounded.next_down()
        } else {
            rounded
        })
    });
    let max = bounds.max.map(|value| {
        let rounded = value as f32;
        f64::from(if f64::from(rounded) < value {
            rounded.next_up()
        } else {
            rounded
        })
    });
    if !is_finite(min) || !is_finite(max) {
        return Err(precision::unrepresentable());
    }
    let corners = (0..8).map(|bits| {
        std::array::from_fn(|axis| {
            if bits & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        })
    });
    let hull = Hull::build(corners, ledger, control)?;
    if !precision::stable_in_f32(&hull, ledger, control)? {
        return Err(precision::unrepresentable());
    }
    hull.verify(points.iter().copied(), ledger, control)?;
    Ok(hull)
}

pub(super) fn outer_hull(
    hull: &Hull,
    points: &[Vec3D],
    limit: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Hull, ModelError> {
    // Four outward support planes can bound a tetrahedron even when their original
    // faces have additional vertices. Only intersect planes moved beyond the source.
    let frame = Frame::new(&hull.vertices, ledger, control)?;
    let planes = support_planes(hull, points, frame, ledger, control)?;
    let mut best: Option<(f64, [Vec3D; 4], [[usize; 3]; 4])> = None;
    for (a, pa) in planes.iter().enumerate() {
        for (b, pb) in planes.iter().enumerate().take(a) {
            for (c, pc) in planes.iter().enumerate().take(b) {
                for pd in &planes[..c] {
                    control.check()?;
                    ledger.charge_work(16)?;
                    let Some((volume, local)) = tetrahedron([*pa, *pb, *pc, *pd]) else {
                        continue;
                    };
                    if best
                        .as_ref()
                        .is_some_and(|(smallest, ..)| volume >= *smallest)
                    {
                        continue;
                    }
                    // Intersections can round inward when restored to source space.
                    let vertices = local.map(|point| frame.source(point).map(canonical_float));
                    if vertices.into_iter().all(is_finite)
                        && let Some(faces) = tetrahedron_faces(&vertices, [0, 1, 2, 3])
                        && encloses(&vertices, &faces, points.iter().copied(), ledger, control)?
                    {
                        best = Some((volume, vertices, faces));
                    }
                }
            }
        }
    }
    let (_, vertices, faces) = best.ok_or_else(|| invalid(&format!(
        "convex_hull max_vertices {limit} cannot enclose the source using the available support planes"
    )))?;
    ledger.charge_buffer(vertices.len(), size_of::<Vec3D>() + size_of::<[usize; 3]>())?;
    Ok(Hull {
        vertices: vertices.to_vec(),
        faces: faces.to_vec(),
    })
}

#[derive(Clone, Copy)]
struct Support {
    normal: Vec3D,
    offset: f64,
}

fn support_planes(
    hull: &Hull,
    source: &[Vec3D],
    frame: Frame,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<Support>, ModelError> {
    // Bound combinatorial work. Include directions that are furthest from those
    // already chosen, so dense tessellation of a single side cannot fill the set.
    const MAX_PLANES: usize = 12;
    ledger.charge_buffer(hull.faces.len(), size_of::<Vec3D>())?;
    let mut normals = Vec::with_capacity(hull.faces.len());
    ledger.charge_work(hull.faces.len())?;
    for &face in &hull.faces {
        control.check()?;
        normals.push(Plane::new(face.map(|i| frame.local(hull.vertices[i])))?.normal);
    }
    ledger.charge_buffer(MAX_PLANES, size_of::<Support>())?;
    let mut selected: Vec<Support> = Vec::with_capacity(MAX_PLANES);
    while selected.len() < MAX_PLANES {
        control.check()?;
        ledger.charge_work(product(normals.len(), selected.len().max(1))?)?;
        let mut best = (f64::INFINITY, normals[0]);
        for &normal in &normals {
            control.check()?;
            let mut similarity = -1.0_f64;
            for prior in &selected {
                control.check()?;
                similarity = similarity.max(dot(prior.normal, normal));
            }
            if similarity < best.0 {
                best = (similarity, normal);
            }
        }
        if best.0 > 1.0 - TOLERANCE {
            break;
        }
        let normal = best.1;
        let mut offset = f64::NEG_INFINITY;
        ledger.charge_work(source.len())?;
        for &point in source {
            control.check()?;
            offset = offset.max(dot(normal, frame.local(point)));
        }
        selected.push(Support {
            normal,
            offset: offset + 8.0 * TOLERANCE,
        });
    }
    Ok(selected)
}

fn tetrahedron(planes: [Support; 4]) -> Option<(f64, [Vec3D; 4])> {
    let mut points = [[0.0; 3]; 4];
    for i in 0..4 {
        let point = intersection([
            planes[(i + 1) % 4],
            planes[(i + 2) % 4],
            planes[(i + 3) % 4],
        ])?;
        if dot(planes[i].normal, point) >= planes[i].offset - TOLERANCE {
            return None;
        }
        points[i] = point;
    }
    let [a, b, c, d] = points;
    let volume = dot(sub(b, a), cross(sub(c, a), sub(d, a))).abs();
    (volume.is_finite() && volume > 0.0).then_some((volume, points))
}

fn intersection([a, b, c]: [Support; 3]) -> Option<Vec3D> {
    let bc = cross(b.normal, c.normal);
    let ca = cross(c.normal, a.normal);
    let ab = cross(a.normal, b.normal);
    let det = dot(a.normal, bc);
    if det.abs() <= 1e-9 {
        return None;
    }
    let point = mul_scalar(
        add(
            add(mul_scalar(bc, a.offset), mul_scalar(ca, b.offset)),
            mul_scalar(ab, c.offset),
        ),
        det.recip(),
    );
    is_finite(point).then_some(point)
}
