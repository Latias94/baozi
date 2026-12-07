//! Directed vertex sectors and the boundaries joining their bevel strips.

use crate::ModelError;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, sub};
use crate::mesh::VertId;

use super::geometry::{Layout, Patch, Vertex, Weld, closest_rails, intersect_planes};
use super::grid::{self, Sphere};
use super::{Arena, Marks, Work, invalid};

struct Sector {
    paths: Vec<Vec<VertId>>,
    ends: Vec<Vec<VertId>>,
    stations: Vec<Vec<f64>>,
}

pub(super) fn resolve(
    vertex: &Vertex<'_, '_>,
    arena: &mut Arena,
    layout: &mut Layout,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let weld = Weld::new(arena);
    let count = vertex.sides.len();
    let mut sector = Sector {
        paths: work.vec(count)?,
        ends: work.vec(count)?,
        stations: work.vec(count)?,
    };
    let mut selected = work.vec(vertex.degree)?;
    for i in 0..count {
        work.step(1)?;
        let p = face_end(vertex, i)?;
        let mut path = work.vec(2)?;
        path.push(weld.point(vertex, p, arena, work)?);
        sector.paths.push(path);
        sector.ends.push(Vec::new());
        sector.stations.push(Vec::new());
        if vertex.rail(i).is_some() {
            selected.push(i);
        }
    }
    let k = vertex.geometry.samples;
    for &i in &selected {
        work.step(1)?;
        let first = sector.paths[i][0];
        let last = sector.paths[vertex.next(i)][0];
        let a = vertex.verify_rail(i, 0, arena.points[first.0 as usize])?;
        let b = vertex.verify_rail(i, k, arena.points[last.0 as usize])?;
        let mut stations = work.vec(k + 1)?;
        for j in 0..=k {
            work.step(1)?;
            stations.push(a + (b - a) * (j as f64 / k as f64));
        }
        sector.stations[i] = stations;
        sector.ends[i] = work.vec(k + 1)?;
        sector.ends[i].push(first);
    }
    let end_face = (vertex.degree == 1 && count == 3).then(|| vertex.prev(selected[0]));
    if let Some(middle) = end_face {
        fit_end_face(vertex, selected[0], middle, &mut sector, work)?;
    } else {
        extend_middle_faces(vertex, &mut sector, arena, work)?;
    }
    if vertex.degree >= 3 {
        separate_adjacent_rails(vertex, &selected, &mut sector, work)?;
    }
    let miter = if let [a, b] = selected.as_slice()
        && exact_miter(vertex, [*a, *b], &mut sector, work)?
    {
        Some([*a, *b])
    } else {
        None
    };
    materialize(vertex, &selected, &mut sector, &weld, miter, arena, work)?;
    if let Some(middle) = end_face {
        let mut path = work.vec(k + 1)?;
        for &id in sector.ends[selected[0]].iter().rev() {
            work.step(1)?;
            path.push(id);
        }
        sector.paths[middle] = path;
    } else {
        let faces = match selected.as_slice() {
            [a, _] if miter.is_some() => {
                mark_miter(vertex, &sector.ends[*a], arena, work)?;
                Vec::new()
            }
            [a, b] => transition(vertex, [*a, *b], &sector, work)?,
            _ => fill(vertex, &selected, &sector, arena, work)?,
        };
        if !faces.is_empty() {
            work.reserve_one(&mut layout.patches)?;
            layout.patches.push(Patch {
                vertex: vertex.id,
                material: vertex.material(work)?,
                faces,
            });
        }
    }
    for (i, (path, end)) in sector.paths.into_iter().zip(sector.ends).enumerate() {
        work.step(1)?;
        let half = vertex.sides[i].half.0 as usize;
        layout.paths[half] = Some(path);
        if !end.is_empty() {
            layout.ends[half] = Some(end);
        }
    }
    Ok(())
}

fn face_end(vertex: &Vertex<'_, '_>, i: usize) -> Result<Vec3D, ModelError> {
    let prev = vertex.prev(i);
    let selected = (vertex.rail(prev).is_some(), vertex.rail(i).is_some());
    if selected == (false, false) {
        return Ok([0.0; 3]);
    }
    let [a, b] = vertex.inward(i)?;
    let width = vertex.geometry.width;
    let p = match selected {
        (true, true) => {
            let denom = 1.0 + dot(a, b);
            if denom <= 0.0 {
                return Err(invalid("opposing bevel offsets cannot be mitered"));
            }
            mul_scalar(add(a, b), width / denom)
        }
        (true, false) => along_side(vertex, i, a)?,
        (false, true) => along_side(vertex, prev, b)?,
        (false, false) => unreachable!("handled unchanged sector"),
    };
    if !p.into_iter().all(f64::is_finite) {
        return Err(invalid("bevel sector intersections are not finite"));
    }
    Ok(p)
}

fn along_side(vertex: &Vertex<'_, '_>, side: usize, inward: Vec3D) -> Result<Vec3D, ModelError> {
    let side = vertex.sides[side];
    let denom = dot(inward, side.ray);
    // A negative intersection is an extension through a reflex sector. Its
    // finite bridge is checked together with the retained face and sweep.
    let station = if denom > 0.0 {
        let station = vertex.geometry.width / denom;
        if station >= side.length {
            return Err(invalid("bevel consumes an unselected edge"));
        }
        station
    } else if denom < 0.0 {
        vertex.geometry.width / denom
    } else {
        return Err(invalid(
            "parallel bevel sector cannot meet its unselected edge",
        ));
    };
    Ok(mul_scalar(side.ray, station))
}

fn fit_end_face(
    vertex: &Vertex<'_, '_>,
    i: usize,
    middle: usize,
    sector: &mut Sector,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let normal = vertex.normal(middle);
    let divisor = dot(vertex.sides[i].ray, normal);
    if divisor.abs() <= 1e-6 {
        return Err(invalid(
            "bevel rails do not cross the end support transversely",
        ));
    }
    let last = vertex.geometry.samples;
    for (j, station) in sector.stations[i].iter_mut().enumerate().take(last).skip(1) {
        work.step(1)?;
        *station = -dot(vertex.offset(i, j), normal) / divisor;
    }
    Ok(())
}

fn extend_middle_faces(
    vertex: &Vertex<'_, '_>,
    sector: &mut Sector,
    arena: &Arena,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    for i in 0..vertex.sides.len() {
        work.step(1)?;
        let prev = vertex.prev(i);
        let next = vertex.next(i);
        if vertex.rail(i).is_some() || vertex.rail(prev).is_some() {
            continue;
        }
        let a = if vertex.rail(vertex.prev(prev)).is_some() {
            sector.paths[prev][0]
        } else {
            vertex.id
        };
        let b = if vertex.rail(next).is_some() {
            sector.paths[next][0]
        } else {
            vertex.id
        };
        let [p, q] = [a, b].map(|id| sub(arena.points[id.0 as usize], vertex.origin));
        // Use the bridge only on the part of the original face fan it cuts.
        // A reflex bridge keeps the original point as a single perimeter anchor.
        let convex = dot(
            cross(vertex.sides[i].ray, vertex.sides[prev].ray),
            vertex.normal(i),
        ) > 0.0;
        if convex && dot(p, vertex.sides[prev].ray) >= 0.0 && dot(q, vertex.sides[i].ray) >= 0.0 {
            if a != vertex.id && b != vertex.id {
                let seed = vertex.sides[i].face;
                let mut region = None;
                for candidate in &vertex.geometry.supports.regions {
                    work.step(1)?;
                    if candidate.seed == seed {
                        region = Some(candidate);
                        break;
                    }
                }
                let region = region.expect("mapped support region");
                if !super::polygon::interior_bridge(
                    vertex.geometry.source,
                    &region.loops,
                    vertex.id,
                    [a, b].map(|id| arena.points[id.0 as usize]),
                    vertex.normal(i),
                    work,
                )? {
                    return Err(invalid(
                        "bevel sector bridge crosses its finite support face",
                    ));
                }
            }
            sector.paths[i][0] = a;
            if a != b {
                sector.paths[i].push(b);
            }
        }
    }
    Ok(())
}

fn separate_adjacent_rails(
    vertex: &Vertex<'_, '_>,
    selected: &[usize],
    sector: &mut Sector,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let k = vertex.geometry.samples;
    let margin = (vertex.geometry.width * 1e-9).max(vertex.eps * 8.0);
    for (&i, &next) in selected.iter().zip(selected.iter().cycle().skip(1)) {
        work.step(1)?;
        for j in 1..k {
            work.step(1)?;
            let [a, b] = [vertex.offset(i, k - j), vertex.offset(next, j)];
            let [u, v] = [vertex.sides[i].ray, vertex.sides[next].ray];
            let Some([s, t]) = closest_rails(a, u, b, v) else {
                continue;
            };
            let gap = length(sub(add(a, mul_scalar(u, s)), add(b, mul_scalar(v, t))));
            let a_start = sector.stations[i][k - j];
            let b_start = sector.stations[next][j];
            if gap <= vertex.eps && s >= a_start - vertex.eps && t >= b_start - vertex.eps {
                if s + margin >= vertex.sides[i].length || t + margin >= vertex.sides[next].length {
                    return Err(invalid("adjacent bevel rails collide beyond the corner"));
                }
                sector.stations[i][k - j] = a_start.max(s + margin);
                sector.stations[next][j] = b_start.max(t + margin);
            }
        }
    }
    for &i in selected {
        work.step(1)?;
        let stations = &sector.stations[i];
        let direction = if stations[0] <= stations[k] {
            1.0
        } else {
            -1.0
        };
        for pair in stations.windows(2) {
            work.step(1)?;
            if (pair[1] - pair[0]) * direction < -vertex.eps {
                return Err(invalid(
                    "adjacent rail collision requires nonmonotonic setbacks",
                ));
            }
        }
    }
    Ok(())
}

fn exact_miter(
    vertex: &Vertex<'_, '_>,
    [i, j]: [usize; 2],
    sector: &mut Sector,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    if sector.paths[i][0] != sector.paths[vertex.next(j)][0]
        || sector.paths[j][0] != sector.paths[vertex.next(i)][0]
    {
        return Ok(false);
    }
    let [u, v] = [vertex.sides[i].ray, vertex.sides[j].ray];
    let k = vertex.geometry.samples;
    let mut stations = work.vec(k.saturating_sub(1))?;
    for layer in 1..k {
        work.step(1)?;
        let a = vertex.offset(i, layer);
        let b = vertex.offset(j, k - layer);
        let pair = if let Some(pair) = closest_rails(a, u, b, v) {
            pair
        } else if dot(u, v) < 0.0 && length(sub(a, b)) <= vertex.eps {
            [0.0; 2]
        } else {
            return Ok(false);
        };
        let [s, t] = pair;
        if !s.is_finite()
            || !t.is_finite()
            || length(sub(add(a, mul_scalar(u, s)), add(b, mul_scalar(v, t)))) > vertex.eps
        {
            return Ok(false);
        }
        stations.push(pair);
    }
    for (layer, [a, b]) in stations.into_iter().enumerate() {
        work.step(1)?;
        sector.stations[i][layer + 1] = a;
        sector.stations[j][k - layer - 1] = b;
    }
    Ok(true)
}

fn materialize(
    vertex: &Vertex<'_, '_>,
    selected: &[usize],
    sector: &mut Sector,
    weld: &Weld,
    miter: Option<[usize; 2]>,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let k = vertex.geometry.samples;
    for &i in selected {
        work.step(1)?;
        for j in 1..k {
            work.step(1)?;
            let delta = add(
                vertex.offset(i, j),
                mul_scalar(vertex.sides[i].ray, sector.stations[i][j]),
            );
            let id = if let Some([a, b]) = miter
                && i == b
            {
                sector.ends[a][k - j]
            } else {
                weld.point(vertex, delta, arena, work)?
            };
            vertex.verify_rail(i, j, arena.points[id.0 as usize])?;
            if sector.ends[i].last() == Some(&id) {
                return Err(invalid("bevel collapses adjacent arc samples"));
            }
            sector.ends[i].push(id);
        }
        let last = sector.paths[vertex.next(i)][0];
        if sector.ends[i].last() == Some(&last) {
            return Err(invalid("bevel collapses adjacent arc samples"));
        }
        sector.ends[i].push(last);
    }
    Ok(())
}

fn mark_miter(
    vertex: &Vertex<'_, '_>,
    seam: &[VertId],
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let mut sharp = false;
    for side in &vertex.sides {
        work.step(1)?;
        sharp |= vertex.geometry.rails[side.edge.0 as usize].is_none()
            && vertex.geometry.is_sharp(side.edge);
    }
    if sharp {
        for p in seam.windows(2) {
            work.step(1)?;
            arena.mark(
                p[0],
                p[1],
                Marks {
                    hard: true,
                    ..Marks::default()
                },
                work,
            )?;
        }
    }
    Ok(())
}

fn transition(
    vertex: &Vertex<'_, '_>,
    [a, b]: [usize; 2],
    sector: &Sector,
    work: &mut Work<'_>,
) -> Result<Vec<Vec<VertId>>, ModelError> {
    let k = vertex.geometry.samples;
    let left = &sector.ends[a];
    let right = &sector.ends[b];
    let start = gap(vertex, b, a, sector, work)?;
    let end = gap(vertex, a, b, sector, work)?;
    let mut faces = work.vec(k)?;
    for j in 0..k {
        work.step(1)?;
        let mut face = work.vec(
            4 + if j == 0 { start.len() } else { 0 } + if j + 1 == k { end.len() } else { 0 },
        )?;
        face.extend([left[j + 1], left[j]]);
        if j == 0 {
            append(&mut face, start.iter().rev().copied(), work)?;
        }
        append(&mut face, [right[k - j], right[k - j - 1]], work)?;
        if j + 1 == k {
            append(&mut face, end.iter().rev().copied(), work)?;
        }
        close(&mut face);
        if face.len() >= 3 {
            faces.push(face);
        }
    }
    Ok(faces)
}

fn gap(
    vertex: &Vertex<'_, '_>,
    a: usize,
    b: usize,
    sector: &Sector,
    work: &mut Work<'_>,
) -> Result<Vec<VertId>, ModelError> {
    let mut path = Vec::new();
    let mut i = vertex.next(a);
    loop {
        work.step(1)?;
        append(&mut path, sector.paths[i].iter().copied(), work)?;
        if i == b {
            return Ok(path);
        }
        i = vertex.next(i);
    }
}

fn fill(
    vertex: &Vertex<'_, '_>,
    selected: &[usize],
    sector: &Sector,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<Vec<Vec<VertId>>, ModelError> {
    let k = vertex.geometry.samples;
    let mut boundary = Vec::new();
    let mut regular = selected.len() >= 3;
    for (&a, &b) in selected.iter().zip(selected.iter().cycle().skip(1)) {
        work.step(1)?;
        append(&mut boundary, sector.ends[a].iter().copied(), work)?;
        let bridge = gap(vertex, a, b, sector, work)?;
        regular &= bridge.len() == 1;
        append(&mut boundary, bridge, work)?;
    }
    close(&mut boundary);
    if boundary.len() < 3 {
        return Err(invalid("bevel corner has no positive-area perimeter"));
    }
    boundary[1..].reverse();
    let samples = (regular && boundary.len() == selected.len() * k).then_some(k);
    let sphere = if samples.is_some() && k >= 2 {
        fit_sphere(vertex, selected, work)?
    } else {
        None
    };
    grid::fill(boundary, samples, sphere, vertex.id, arena, work)
}

fn fit_sphere(
    vertex: &Vertex<'_, '_>,
    selected: &[usize],
    work: &mut Work<'_>,
) -> Result<Option<Sphere>, ModelError> {
    let rail = vertex.rail(selected[0]).expect("selected rail");
    let radius = rail.radius;
    let sign = rail.angle.signum();
    if radius > 100.0 * vertex.geometry.width {
        return Ok(None);
    }
    for &i in selected {
        work.step(1)?;
        let other = vertex.rail(i).expect("selected rail");
        if other.angle.signum() != sign || (radius - other.radius).abs() > 1e-6 * radius {
            return Ok(None);
        }
    }
    let a = vertex.normal(0);
    let mut b = a;
    let mut area = 0.0;
    for i in 1..vertex.sides.len() {
        work.step(1)?;
        let n = vertex.normal(i);
        let size = length(cross(a, n));
        if size > area {
            b = n;
            area = size;
        }
    }
    let mut c = a;
    let mut det = 0.0;
    for i in 1..vertex.sides.len() {
        work.step(1)?;
        let n = vertex.normal(i);
        let size = dot(cross(a, b), n).abs();
        if size > det {
            c = n;
            det = size;
        }
    }
    let offset = -sign * radius;
    let Some(center) = intersect_planes([a, b, c], [offset; 3], 1e-6) else {
        return Ok(None);
    };
    for i in 0..vertex.sides.len() {
        work.step(1)?;
        if (dot(vertex.normal(i), center) - offset).abs() > 1e-6 * radius {
            return Ok(None);
        }
    }
    Ok(Some(Sphere { center, radius }))
}

fn append(
    path: &mut Vec<VertId>,
    ids: impl IntoIterator<Item = VertId>,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    for id in ids {
        work.step(1)?;
        if path.last() != Some(&id) {
            work.reserve_one(path)?;
            path.push(id);
        }
    }
    Ok(())
}

fn close(path: &mut Vec<VertId>) {
    if path.len() > 1 && path.first() == path.last() {
        path.pop();
    }
}
