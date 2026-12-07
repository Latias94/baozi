//! Intersect the full local convex fan with the chamfer planes.

use std::cmp::Ordering::Greater;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use crate::ModelError;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, sub};
use crate::mesh::PolyMesh;

use super::geometry::{Layout, Patch, Vertex, Weld, unit};
use super::{Arena, MAP_ENTRY_BYTES, Marks, Work, invalid};

#[derive(Clone, Copy)]
struct Plane {
    normal: Vec3D,
    distance: f64,
}

#[derive(Clone, Copy)]
enum Surface {
    Support(usize),
    Edge(usize),
    Corner,
    Base,
}

struct Polygon {
    surface: Surface,
    ids: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Point {
    delta: Vec3D,
    far: bool,
}

pub(super) fn resolve(
    vertex: &Vertex<'_, '_>,
    arena: &mut Arena,
    layout: &mut Layout,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let count = vertex.sides.len();
    if count < 3 {
        return Ok(false);
    }
    let source = vertex.geometry.source;
    let supports = &vertex.geometry.supports;
    let mut tips = work.vec(count)?;
    for side in &vertex.sides {
        work.step(1)?;
        let edge = source.half_edges()[side.half.0 as usize];
        tips.push(source.positions[edge.destination.0 as usize]);
    }
    let mut axis = [0.0; 3];
    for i in 0..count {
        work.step(1)?;
        let n = vertex.normal(i);
        let ray = vertex.sides[i].ray;
        let prev = vertex.prev(i);
        if vertex.rail(i).is_some_and(|rail| rail.angle < 0.0)
            || dot(cross(ray, vertex.sides[prev].ray), n) <= 0.0
        {
            return Ok(false);
        }
        let face = vertex.sides[i].face;
        if source.has_tessellation(face) && supports.planar[face.0 as usize] != Some(true) {
            return Ok(false);
        }
        // Use the source coordinates so normalization cannot change the sign
        // of a shallow fold. The predicate filters clear signs in floating point.
        let triangle = [vertex.origin, tips[i], tips[prev]];
        for (j, &tip) in tips.iter().enumerate() {
            work.step(1)?;
            if j != i && j != prev && PolyMesh::sweep_orientation(triangle, tip) == Greater {
                return Ok(false);
            }
        }
        axis = add(axis, n);
    }
    let Ok(axis) = unit(axis) else {
        return Ok(false);
    };
    let mut extent: f64 = vertex.geometry.width;
    for side in &vertex.sides {
        work.step(1)?;
        let projection = -dot(axis, side.ray);
        if projection <= 1e-12 {
            return Ok(false);
        }
        extent = extent.max(side.length * projection);
    }
    let (mut points, mut polygons) = make_cone(vertex, axis, extent * 2.0, work)?;
    for i in 0..count {
        work.step(1)?;
        if vertex.rail(i).is_some() {
            let normal = unit(add(vertex.normal(i), vertex.normal(vertex.next(i))))?;
            let distance = dot(normal, vertex.offset(i, 0));
            cut(
                &mut points,
                &mut polygons,
                Plane { normal, distance },
                Surface::Edge(i),
                vertex,
                work,
            )?;
        }
    }
    if vertex.degree >= 3 {
        if let Some(plane) = corner_plane(vertex, work)? {
            cut(
                &mut points,
                &mut polygons,
                plane,
                Surface::Corner,
                vertex,
                work,
            )?;
        } else {
            cap_from_chords(&points, &mut polygons, work)?;
        }
    }
    emit(vertex, points, polygons, arena, layout, work)?;
    Ok(true)
}

fn corner_plane(vertex: &Vertex<'_, '_>, work: &mut Work<'_>) -> Result<Option<Plane>, ModelError> {
    let count = vertex.sides.len();
    let mut points = work.vec(count)?;
    for i in 0..count {
        work.step(1)?;
        let prev = vertex.prev(i);
        let [a, b] = [vertex.sides[prev].ray, vertex.sides[i].ray];
        let sin = length(cross(a, b));
        if sin <= 64.0 * f64::EPSILON {
            return Ok(None);
        }
        let inset = vertex.geometry.width / sin;
        points.push(add(
            mul_scalar(a, if vertex.rail(i).is_some() { inset } else { 0.0 }),
            mul_scalar(
                b,
                if vertex.rail(prev).is_some() {
                    inset
                } else {
                    0.0
                },
            ),
        ));
    }
    let origin = points[0];
    let mut area = [0.0; 3];
    for edge in points[1..].windows(2) {
        work.step(1)?;
        area = add(area, cross(sub(edge[0], origin), sub(edge[1], origin)));
    }
    let Ok(mut normal) = unit(area) else {
        return Ok(None);
    };
    if dot(normal, origin) > 0.0 {
        normal = mul_scalar(normal, -1.0);
    }
    let distance = dot(normal, origin);
    let eps = vertex.eps.min(vertex.geometry.width * 1e-8);
    if distance >= -eps {
        return Ok(None);
    }
    for point in points {
        work.step(1)?;
        if (dot(normal, point) - distance).abs() <= eps {
            continue;
        }
        return Ok(None);
    }
    Ok(Some(Plane { normal, distance }))
}

fn make_cone(
    vertex: &Vertex<'_, '_>,
    axis: Vec3D,
    extent: f64,
    work: &mut Work<'_>,
) -> Result<(Vec<Point>, Vec<Polygon>), ModelError> {
    let count = vertex.sides.len();
    let mut points = work.vec(count + 1)?;
    let mut polygons = work.vec(count + 1 + vertex.degree + 1)?;
    let mut base = work.vec(count)?;
    points.push(Point {
        delta: [0.0; 3],
        far: false,
    });
    for (i, side) in vertex.sides.iter().enumerate() {
        work.step(1)?;
        let delta = mul_scalar(side.ray, extent / -dot(axis, side.ray));
        if !delta.into_iter().all(f64::is_finite) {
            return Err(invalid("unresolvable local chamfer fan"));
        }
        points.push(Point { delta, far: true });
        base.push(i + 1);
        let mut ids = work.vec(3)?;
        ids.extend([0, i + 1, vertex.prev(i) + 1]);
        polygons.push(Polygon {
            surface: Surface::Support(i),
            ids,
        });
    }
    polygons.push(Polygon {
        surface: Surface::Base,
        ids: base,
    });
    Ok((points, polygons))
}

fn cut(
    points: &mut Vec<Point>,
    polygons: &mut Vec<Polygon>,
    plane: Plane,
    surface: Surface,
    vertex: &Vertex<'_, '_>,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let eps = vertex.eps.min(vertex.geometry.width * 1e-8);
    let mut distances = work.vec(points.len())?;
    for point in points.iter() {
        work.step(1)?;
        let d = dot(plane.normal, point.delta) - plane.distance;
        distances.push(if d.abs() <= eps { 0.0 } else { d });
    }
    let mut intersections = BTreeMap::new();
    let mut boundary = BTreeMap::new();
    for polygon in polygons.iter_mut() {
        work.step(1)?;
        let mut clipped = work.vec(polygon.ids.len() + 1)?;
        for (&a, &b) in polygon.ids.iter().zip(polygon.ids.iter().cycle().skip(1)) {
            work.step(1)?;
            let [da, db] = [distances[a], distances[b]];
            if da <= 0.0 {
                work.reserve_one(&mut clipped)?;
                clipped.push(a);
            }
            if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                let key = [a.min(b), a.max(b)];
                let id = match intersections.entry(key) {
                    Entry::Occupied(hit) => *hit.get(),
                    Entry::Vacant(slot) => {
                        work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                        work.reserve_one(points)?;
                        let (p, q, p_dist, q_dist) = if da.abs() <= db.abs() {
                            (points[a], points[b], da, db)
                        } else {
                            (points[b], points[a], db, da)
                        };
                        let t = p_dist / (p_dist - q_dist);
                        let delta = add(p.delta, mul_scalar(sub(q.delta, p.delta), t));
                        let id = points.len();
                        points.push(Point {
                            delta,
                            far: p.far && q.far,
                        });
                        *slot.insert(id)
                    }
                };
                work.reserve_one(&mut clipped)?;
                clipped.push(id);
            }
        }
        if clipped.len() < 3 {
            return Err(invalid("bevel consumes a local support or chamfer face"));
        }
        let on_plane = |i: usize| distances.get(i).is_none_or(|&d| d == 0.0);
        for (&a, &b) in clipped.iter().zip(clipped.iter().cycle().skip(1)) {
            work.step(1)?;
            if on_plane(a) && on_plane(b) {
                work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                if boundary.insert(b, a).is_some() {
                    return Err(invalid("local chamfer has an ambiguous cut boundary"));
                }
            }
        }
        polygon.ids = clipped;
    }
    let ids = boundary_loop(boundary, work)?;
    polygons.push(Polygon { surface, ids });
    Ok(())
}

fn boundary_loop(
    mut boundary: BTreeMap<usize, usize>,
    work: &mut Work<'_>,
) -> Result<Vec<usize>, ModelError> {
    if boundary.len() < 3 {
        return Err(invalid("local chamfer cut has zero area"));
    }
    let mut ids = work.vec(boundary.len())?;
    let start = *boundary.first_key_value().expect("nonempty cut").0;
    let mut id = start;
    loop {
        work.step(1)?;
        ids.push(id);
        id = boundary
            .remove(&id)
            .ok_or_else(|| invalid("local chamfer cut is open"))?;
        if id == start {
            break;
        }
    }
    if !boundary.is_empty() {
        return Err(invalid("local chamfer cut has disjoint boundaries"));
    }
    Ok(ids)
}

fn cap_from_chords(
    points: &[Point],
    polygons: &mut Vec<Polygon>,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    // Replace each clipped face's near chain with its chord. Its endpoints
    // lie on the retained half-spaces, as does every triangle of the cap.
    let mut chords = BTreeSet::new();
    for polygon in polygons.iter_mut() {
        work.step(1)?;
        if matches!(polygon.surface, Surface::Base) {
            continue;
        }
        let ids = &mut polygon.ids;
        let start = near_start(ids, points, work)?;
        ids.rotate_left(start);
        let mut count = 0;
        for &id in ids.iter() {
            work.step(1)?;
            if points[id].far {
                break;
            }
            count += 1;
        }
        if count == 0 {
            return Err(invalid("bevel consumes a local corner"));
        }
        if count > 1 {
            let (a, b) = (ids[0], ids[count - 1]);
            if !chords.remove(&[a, b]) {
                work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                if !chords.insert([b, a]) {
                    return Err(invalid("local chamfer corner has repeated chords"));
                }
            }
            work.step(ids.len())?;
            ids.drain(1..count - 1);
        }
    }
    if !chords.is_empty() {
        let mut boundary = BTreeMap::new();
        for [a, b] in chords {
            work.step(1)?;
            work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
            if boundary.insert(a, b).is_some() {
                return Err(invalid("local chamfer corner has an ambiguous boundary"));
            }
        }
        let ids = boundary_loop(boundary, work)?;
        polygons.push(Polygon {
            surface: Surface::Corner,
            ids,
        });
    }
    Ok(())
}

fn near_start(ids: &[usize], points: &[Point], work: &mut Work<'_>) -> Result<usize, ModelError> {
    for (i, &p) in ids.iter().enumerate() {
        work.step(1)?;
        let j = (i + 1) % ids.len();
        if points[p].far && !points[ids[j]].far {
            return Ok(j);
        }
    }
    Ok(0)
}

fn emit(
    vertex: &Vertex<'_, '_>,
    points: Vec<Point>,
    polygons: Vec<Polygon>,
    arena: &mut Arena,
    layout: &mut Layout,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let weld = Weld::new(arena);
    let mut ids = work.vec(points.len())?;
    ids.resize(points.len(), None);
    for polygon in polygons {
        work.step(1)?;
        if matches!(polygon.surface, Surface::Base) {
            continue;
        }
        let mut chain = work.vec(polygon.ids.len())?;
        let start = near_start(&polygon.ids, &points, work)?;
        for &p in polygon
            .ids
            .iter()
            .cycle()
            .skip(start)
            .take(polygon.ids.len())
        {
            work.step(1)?;
            if points[p].far {
                break;
            }
            let id = if let Some(id) = ids[p] {
                id
            } else {
                let id = weld.point(vertex, points[p].delta, arena, work)?;
                ids[p] = Some(id);
                id
            };
            if chain.last() != Some(&id) {
                chain.push(id);
            }
        }
        if chain.is_empty() {
            return Err(invalid("bevel consumes a local corner"));
        }
        match polygon.surface {
            Surface::Support(i) => layout.paths[vertex.sides[i].half.0 as usize] = Some(chain),
            Surface::Edge(i) => {
                let first = arena.points[chain[0].0 as usize];
                let last = arena.points[chain[chain.len() - 1].0 as usize];
                vertex.verify_rail(i, 0, first)?;
                vertex.verify_rail(i, 1, last)?;
                layout.ends[vertex.sides[i].half.0 as usize] = Some(chain);
            }
            Surface::Corner => {
                if chain.len() != polygon.ids.len()
                    || chain.len() < 3
                    || chain.first() == chain.last()
                {
                    return Err(invalid("local chamfer corner cap is degenerate"));
                }
                let mut faces = work.vec(1)?;
                faces.push(chain);
                work.reserve_one(&mut layout.patches)?;
                layout.patches.push(Patch {
                    vertex: vertex.id,
                    material: vertex.material(work)?,
                    faces,
                });
            }
            Surface::Base => unreachable!(),
        }
    }
    if vertex.degree == 2 && vertex.hard_miter {
        mark_miter(vertex, layout, arena, work)?;
    }
    Ok(())
}

fn mark_miter(
    vertex: &Vertex<'_, '_>,
    layout: &Layout,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let mut ends = [None; 2];
    let mut count = 0;
    for side in &vertex.sides {
        work.step(1)?;
        if let Some(end) = &layout.ends[side.half.0 as usize] {
            ends[count] = Some(end);
            count += 1;
        }
    }
    let [Some(a), Some(b)] = ends else {
        return Ok(());
    };
    for edge in a.windows(2) {
        work.step(1)?;
        for opposite in b.windows(2) {
            work.step(1)?;
            if edge[0] == opposite[1] && edge[1] == opposite[0] {
                arena.mark(
                    edge[0],
                    edge[1],
                    Marks {
                        hard: true,
                        ..Marks::default()
                    },
                    work,
                )?;
            }
        }
    }
    Ok(())
}
