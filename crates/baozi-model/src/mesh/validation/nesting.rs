use std::cmp::Ordering::{Equal, Greater, Less};

use crate::error::ModelError;
use crate::math::Vec3D;
use crate::mesh::{VolumeSum, non_manifold};

use super::predicates::{determinant, orient3};
use super::{Component, Triangle, ValidationWork};

pub(super) fn check_winding(
    components: &[Component],
    order: &[usize],
    triangles: &[Triangle],
    positions: &[Vec3D],
    work: &mut ValidationWork<'_>,
) -> Result<f64, ModelError> {
    let mut net_volume = VolumeSum::default();
    for (index, component) in components.iter().enumerate() {
        let mut depth = 0_usize;
        // The components' surfaces are embedded and disjoint. Any vertex of this
        // component therefore has the same containment relation to another shell.
        for (other_index, other) in components.iter().enumerate() {
            work.step(1)?;
            if index == other_index
                || !(0..3).all(|axis| {
                    component.point[axis] > other.bounds.min[axis]
                        && component.point[axis] < other.bounds.max[axis]
                })
            {
                continue;
            }
            let inside = ray_parity(
                component.point,
                &order[other.triangles.clone()],
                triangles,
                positions,
                work,
            )?
            .ok_or_else(|| {
                non_manifold(format!(
                    "indeterminate nesting of shells at faces {} and {}",
                    component.face.0, other.face.0
                ))
            })?;
            depth += usize::from(inside);
        }
        if component.volume.is_sign_positive() != depth.is_multiple_of(2) {
            return Err(non_manifold(format!(
                "shell starting at face {} has signed volume {} at nesting depth {depth}",
                component.face.0, component.volume
            )));
        }
        net_volume.add(component.volume);
    }
    Ok(net_volume.total)
}

fn ray_parity(
    point: Vec3D,
    shell: &[usize],
    triangles: &[Triangle],
    positions: &[Vec3D],
    work: &mut ValidationWork<'_>,
) -> Result<Option<bool>, ModelError> {
    // Integer directions keep every predicate exact, including fallback rays.
    const DIRECTIONS: [Vec3D; 9] = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 2.0, 3.0],
        [-2.0, 3.0, 5.0],
        [3.0, -5.0, 7.0],
        [5.0, 7.0, -11.0],
        [-7.0, 11.0, 13.0],
        [11.0, -13.0, 17.0],
    ];
    // Each plane through the origin excludes at most two points of the moment
    // curve (1, t, t²). A triangle contributes at most three edge planes and
    // one parallel direction plane. If the origin is collinear with an edge,
    // hitting that edge requires a ray parallel to the triangle plane.
    let retries = shell.len().saturating_mul(8).saturating_add(1);
    // Both t and t² are exactly representable in this range.
    let fallback = (1..=1 << 26).take(retries).map(|t| {
        let t = f64::from(t);
        [1.0, t, t * t]
    });
    'ray: for direction in DIRECTIONS.into_iter().chain(fallback) {
        let mut inside = false;
        for &index in shell {
            work.step(1)?;
            let Some(hit) = ray_hit(point, direction, triangles[index].points(positions)) else {
                continue 'ray;
            };
            inside ^= hit;
        }
        return Ok(Some(inside));
    }
    Ok(None)
}

fn ray_hit(origin: Vec3D, direction: Vec3D, [a, b, c]: [Vec3D; 3]) -> Option<bool> {
    // These determinants are the signed barycentric numerators of the line's
    // plane crossing. Their sum has the sign of the direction dotted with the
    // plane normal, so the plane sign tells whether the hit is in front of us.
    let sides = [[a, b], [b, c], [c, a]]
        .map(|[p, q]| determinant([p, q, direction], [origin, origin, [0.0; 3]]));
    if sides.contains(&Greater) && sides.contains(&Less) {
        return Some(false);
    }
    let direction_sign = sides.iter().copied().find(|&side| side != Equal)?;
    let plane_sign = orient3([a, b, c], origin);
    if plane_sign == direction_sign {
        return Some(false);
    }
    if plane_sign == Equal || sides.contains(&Equal) {
        return None;
    }
    Some(true)
}
