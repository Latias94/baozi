use std::cmp::Ordering::{Equal, Greater, Less};

use crate::ModelError;
use crate::budget::product;
use crate::math::{Vec3D, cross, dot, sub};
use crate::mesh::{HalfEdgeId, PolyMesh, VertId};
use crate::profile::triangulate_loops_with_control;

use super::pinches::{Pinches, crosses_at};
use super::{Work, invalid};

pub(super) fn projection(normal: Vec3D) -> (usize, usize, usize) {
    let axis = (1..3).fold(0, |a, b| {
        if normal[a].abs() < normal[b].abs() {
            b
        } else {
            a
        }
    });
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    if normal[axis] >= 0.0 {
        (axis, a, b)
    } else {
        (axis, b, a)
    }
}

pub(super) fn triangles(
    points: &[Vec3D],
    ids: &[VertId],
    holes: &[usize],
    normal: Vec3D,
    work: &mut Work<'_>,
) -> Result<Vec<[usize; 3]>, ModelError> {
    let (_, a, b) = projection(normal);
    let origin = points[ids[0].0 as usize];
    let mut projected = work.vec(ids.len())?;
    for &id in ids {
        work.step(1)?;
        let dp = sub(points[id.0 as usize], origin);
        projected.push([dp[a], dp[b]]);
    }
    // The ear search and collinear boundary recovery can scan the whole polygon.
    work.step(product(ids.len(), ids.len())?)?;
    work.ledger.charge_buffer(ids.len(), 384)?;
    triangulate_loops_with_control(&projected, holes, work.control, |error| {
        invalid(format!("bevel polygon triangulation: {error}"))
    })
}

pub(super) fn validate(
    points: &[Vec3D],
    loops: &[Vec<VertId>],
    normal: Vec3D,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    validate_region(points, loops, normal, None, work).map(|_| ())
}

pub(super) fn validate_region(
    points: &[Vec3D],
    loops: &[Vec<VertId>],
    normal: Vec3D,
    pinches: Option<&Pinches<'_>>,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let axes @ (axis, u, v) = projection(normal);
    let mut pinched = false;
    for (i, ring) in loops.iter().enumerate() {
        work.step(1)?;
        if ring.len() < 3 {
            return Err(invalid("bevel collapses a retained face loop"));
        }
        let origin = points[ring[0].0 as usize];
        let mut area = 0.0;
        for (j, [&a, &b]) in edges(ring).enumerate() {
            work.step(1)?;
            let [p, q] = [a, b].map(|id| points[id.0 as usize]);
            let direction = sub(q, p);
            if p[u] == q[u] && p[v] == q[v] {
                return Err(invalid("bevel collapses a retained boundary edge"));
            }
            area += dot(normal, cross(sub(p, origin), sub(q, origin)));
            let after = points[ring[(j + 2) % ring.len()].0 as usize];
            if PolyMesh::projected_orientation([p, q, after], axis) == Equal
                && dot(direction, sub(after, q)) <= 0.0
            {
                return Err(invalid("bevel reverses a retained boundary edge"));
            }
            for (k, [&c, &d]) in edges(ring).enumerate().skip(j + 2) {
                work.step(1)?;
                if j == 0 && k == ring.len() - 1 {
                    continue;
                }
                let [r, s] = [c, d].map(|id| points[id.0 as usize]);
                if intersects([p, q], [r, s], axis, u, v) {
                    return Err(invalid("bevel retained boundary intersects itself"));
                }
            }
            for other in &loops[..i] {
                work.step(1)?;
                for (k, [&c, &d]) in edges(other).enumerate() {
                    work.step(1)?;
                    let [r, s] = [c, d].map(|id| points[id.0 as usize]);
                    if intersects([p, q], [r, s], axis, u, v) {
                        let shared = [a, b].into_iter().find(|id| [c, d].contains(id));
                        let Some(id) = shared.filter(|&id| {
                            pinches.is_some_and(|pinches| pinches.has_source_contact(id))
                        }) else {
                            return Err(invalid("bevel retained boundary crosses a hole"));
                        };
                        let point = points[id.0 as usize];
                        let rays = [
                            neighbors(ring, j + usize::from(id == b)),
                            neighbors(other, k + usize::from(id == d)),
                        ]
                        .map(|ids| ids.map(|v| points[v.0 as usize]));
                        if crosses_at(point, rays, axes) {
                            return Err(invalid("bevel retained boundary crosses a hole"));
                        }
                        pinched = true;
                    }
                }
            }
        }
        if !area.is_finite() || if i == 0 { area <= 0.0 } else { area >= 0.0 } {
            return Err(invalid("bevel reverses a retained face loop"));
        }
        if i == 0 {
            continue;
        }
        let outer = &loops[0];
        let point = sample(points, ring, outer, pinches, work)?;
        if contains(points, outer, point, axes, work)? != Some(true) {
            return Err(invalid(
                "bevel hole must stay inside its retained outer boundary",
            ));
        }
        for other in &loops[1..i] {
            work.step(1)?;
            let point = sample(points, ring, other, pinches, work)?;
            if contains(points, other, point, axes, work)? == Some(true)
                || contains(
                    points,
                    ring,
                    sample(points, other, ring, pinches, work)?,
                    axes,
                    work,
                )? == Some(true)
            {
                return Err(invalid("bevel retained holes overlap"));
            }
        }
    }
    Ok(pinched)
}

fn neighbors(ring: &[VertId], index: usize) -> [VertId; 2] {
    [
        ring[(index + ring.len() - 1) % ring.len()],
        ring[(index + 1) % ring.len()],
    ]
}

fn sample(
    points: &[Vec3D],
    ring: &[VertId],
    other: &[VertId],
    pinches: Option<&Pinches<'_>>,
    work: &mut Work<'_>,
) -> Result<Vec3D, ModelError> {
    for &id in ring {
        work.step(1)?;
        if pinches.is_some_and(|pinches| pinches.has_source_contact(id)) {
            work.step(other.len())?;
            if other.contains(&id) {
                continue;
            }
        }
        return Ok(points[id.0 as usize]);
    }
    Err(invalid(
        "bevel retained boundary shares all of its vertices with a hole",
    ))
}

pub(super) fn edges<T>(ring: &[T]) -> impl Iterator<Item = [&T; 2]> {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| [a, b])
}

pub(super) fn interior_bridge(
    source: &PolyMesh,
    loops: &[Vec<HalfEdgeId>],
    corner: VertId,
    bridge: [Vec3D; 2],
    normal: Vec3D,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let (axis, u, v) = projection(normal);
    let midpoint = std::array::from_fn(|i| bridge[0][i].midpoint(bridge[1][i]));
    let mut inside = false;
    for ring in loops {
        work.step(1)?;
        for id in ring {
            work.step(1)?;
            let half = source.half_edges()[id.0 as usize];
            let ids = [half.origin, half.destination];
            let [a, b] = ids.map(|id| source.positions[id.0 as usize]);
            if !ids.contains(&corner) && intersects(bridge, [a, b], axis, u, v) {
                return Ok(false);
            }
            let side = PolyMesh::projected_orientation([a, b, midpoint], axis);
            if side == Equal && on_segment(a, b, midpoint, u, v) {
                return Ok(false);
            }
            if crosses_ray(a, b, midpoint, side, axis, u, v) {
                inside = !inside;
            }
        }
    }
    Ok(inside)
}

fn intersects([a, b]: [Vec3D; 2], [c, d]: [Vec3D; 2], axis: usize, u: usize, v: usize) -> bool {
    let side = |a, b, p| PolyMesh::projected_orientation([a, b, p], axis);
    let [ac, ad, ca, cb] = [side(a, b, c), side(a, b, d), side(c, d, a), side(c, d, b)];
    let opposite = |a, b| matches!((a, b), (Less, Greater) | (Greater, Less));
    opposite(ac, ad) && opposite(ca, cb)
        || ac == Equal && on_segment(a, b, c, u, v)
        || ad == Equal && on_segment(a, b, d, u, v)
        || ca == Equal && on_segment(c, d, a, u, v)
        || cb == Equal && on_segment(c, d, b, u, v)
}

fn on_segment(a: Vec3D, b: Vec3D, p: Vec3D, u: usize, v: usize) -> bool {
    [u, v]
        .into_iter()
        .all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]))
}

fn crosses_ray(
    a: Vec3D,
    b: Vec3D,
    p: Vec3D,
    side: std::cmp::Ordering,
    axis: usize,
    u: usize,
    v: usize,
) -> bool {
    let left = if u == (axis + 1) % 3 {
        side == Greater
    } else {
        side == Less
    };
    (a[v] > p[v]) != (b[v] > p[v]) && left == (b[v] > a[v])
}

fn contains(
    points: &[Vec3D],
    ring: &[VertId],
    p: Vec3D,
    (axis, u, v): (usize, usize, usize),
    work: &mut Work<'_>,
) -> Result<Option<bool>, ModelError> {
    let mut inside = false;
    for [&a, &b] in edges(ring) {
        work.step(1)?;
        let [a, b] = [a, b].map(|id| points[id.0 as usize]);
        let side = PolyMesh::projected_orientation([a, b, p], axis);
        if side == Equal && on_segment(a, b, p, u, v) {
            return Ok(None);
        }
        if crosses_ray(a, b, p, side, axis, u, v) {
            inside = !inside;
        }
    }
    Ok(Some(inside))
}
