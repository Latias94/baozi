//! Install the same finite seam hits on every incidence of a boundary segment.

use crate::ModelError;
use crate::math::{dot, sub};
use crate::mesh::{Corner, PolyMesh, VertId};

use super::{Arena, MAP_ENTRY_BYTES, Work, invalid, key, polygon};

pub(super) fn order_splits(arena: &mut Arena, work: &mut Work<'_>) -> Result<(), ModelError> {
    for (&[a, b], splits) in &mut arena.splits {
        work.step(1)?;
        let [p, q] = [a, b].map(|id| arena.points[id.0 as usize]);
        let direction = sub(q, p);
        let station = |id: VertId| dot(sub(arena.points[id.0 as usize], p), direction);
        work.sort(splits.len())?;
        splits.sort_unstable_by(|&a, &b| station(a).total_cmp(&station(b)).then(a.cmp(&b)));
        let mut previous = 0.0;
        let end = station(b);
        for &id in splits.iter() {
            work.step(1)?;
            let t = station(id);
            if t <= previous || t >= end {
                return Err(invalid(
                    "protected seam does not split a finite bevel boundary",
                ));
            }
            previous = t;
        }
    }
    Ok(())
}

pub(super) fn ring_has_splits(
    ids: &[VertId],
    arena: &Arena,
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    for [&a, &b] in polygon::edges(ids) {
        work.step(1)?;
        if arena.splits.contains_key(&key(a, b)) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn expanded(
    ids: &[VertId],
    arena: &Arena,
    work: &mut Work<'_>,
) -> Result<Vec<VertId>, ModelError> {
    let mut out = work.vec(ids.len())?;
    for [&a, &b] in polygon::edges(ids) {
        work.step(1)?;
        push_unique(&mut out, a, work)?;
        visit_splits(
            arena,
            a,
            b,
            &mut |id, work| push_unique(&mut out, id, work),
            work,
        )?;
    }
    Ok(out)
}

pub(super) fn expand_corners(
    corners: Vec<Corner>,
    arena: &Arena,
    work: &mut Work<'_>,
) -> Result<Vec<Corner>, ModelError> {
    let mut expanded = Vec::new();
    for [&a, &b] in polygon::edges(&corners) {
        work.step(1)?;
        if expanded.is_empty() && !arena.splits.contains_key(&key(a.vertex, b.vertex)) {
            continue;
        }
        if expanded.is_empty() {
            expanded = work.vec(corners.len() + 1)?;
        }
        break;
    }
    if expanded.capacity() == 0 {
        return Ok(corners);
    }
    for [&a, &b] in polygon::edges(&corners) {
        work.step(1)?;
        work.reserve_one(&mut expanded)?;
        expanded.push(a);
        let [p, q] = [a, b].map(|c| arena.points[c.vertex.0 as usize]);
        let d = sub(q, p);
        let scale = dot(d, d);
        visit_splits(
            arena,
            a.vertex,
            b.vertex,
            &mut |vertex, work| {
                let t = dot(d, sub(arena.points[vertex.0 as usize], p)) / scale;
                let uv0 = std::array::from_fn(|i| {
                    f64::from(a.uv0[i]).mul_add(1.0 - t, f64::from(b.uv0[i]) * t) as f32
                });
                work.reserve_one(&mut expanded)?;
                expanded.push(Corner { vertex, uv0 });
                Ok(())
            },
            work,
        )?;
    }
    Ok(expanded)
}

fn visit_splits(
    arena: &Arena,
    a: VertId,
    b: VertId,
    f: &mut impl FnMut(VertId, &mut Work<'_>) -> Result<(), ModelError>,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    if let Some(splits) = arena.splits.get(&key(a, b)) {
        let mut start = a;
        for i in 0..splits.len() {
            work.step(1)?;
            let id = splits[if a < b { i } else { splits.len() - 1 - i }];
            visit_splits(arena, start, id, f, work)?;
            f(id, work)?;
            start = id;
        }
        visit_splits(arena, start, b, f, work)?;
    }
    Ok(())
}

pub(super) fn restore_marks(
    mesh: &mut PolyMesh,
    arena: &Arena,
    ids: &[Option<VertId>],
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    for (&[a, b], marks) in &arena.marks {
        work.step(1)?;
        let mut start = a;
        let mut mark = |end: VertId, work: &mut Work<'_>| {
            let [p, q] = [start, end].map(|id| ids[id.0 as usize]);
            start = end;
            if let [Some(p), Some(q)] = [p, q] {
                if mesh.edge_id(key(p, q)).is_none() {
                    return Err(invalid("bevel orphaned a protected boundary edge"));
                }
                if marks.construction {
                    work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                    mesh.mark_construction_edge(p, q);
                }
                if marks.hard {
                    work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                    mesh.mark_hard_edge(p, q);
                }
            }
            Ok(())
        };
        visit_splits(arena, a, b, &mut mark, work)?;
        mark(b, work)?;
    }
    Ok(())
}

pub(super) fn push_unique(
    ids: &mut Vec<VertId>,
    id: VertId,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    if ids.last() != Some(&id) {
        work.reserve_one(ids)?;
        ids.push(id);
    }
    Ok(())
}
