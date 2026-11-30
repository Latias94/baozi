use std::ops::Range;

use baozi_core::{Primitive, Scene, TopologyKind};

use super::{
    ordered,
    scene_references::DrawOrder,
    topology::{checkpoint, lower_strips_with_context, validate_topology},
    vertex_map::{Rows, VertexMap, VertexOrder, filled, reserved},
};
use crate::{PassContext, PostProcessError, PostProcessPass};

pub(super) const CACHE_SIZE: usize = 16;

/// Improves triangle cache locality and lays out vertices in first-use order.
///
/// Blended and transmissive materials retain triangle draw order, including variant assignments
/// and materials with animated transmission.
#[derive(Debug, Clone, Copy, Default)]
pub struct OptimizeVertexCache;

impl PostProcessPass for OptimizeVertexCache {
    fn name(&self) -> &'static str {
        "optimize_vertex_cache"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        let workers =
            ordered::primitive_workers(context, &scene.meshes, |primitive| {
                match primitive.topology {
                    TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                        ordered::rows(primitive)
                    }
                    TopologyKind::Triangles if primitive.indices.is_some() => {
                        ordered::rows(primitive)
                    }
                    _ => 0,
                }
            });
        let draw_order = DrawOrder::for_scene(scene, context)?;
        ordered::for_each(
            ordered::primitives(&mut scene.meshes),
            context,
            workers,
            |_, primitive, context, edit| {
                context.check_cancelled()?;
                *edit = match primitive.topology {
                    TopologyKind::Triangles => optimize(primitive, &draw_order, context)?,
                    TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                        let mut lowered = primitive.clone();
                        lower_strips_with_context(&mut lowered, Some(context))?;
                        Some(optimize(&lowered, &draw_order, context)?.unwrap_or(lowered))
                    }
                    _ => None,
                };
                Ok(())
            },
            ordered::replace,
        )
    }
}

fn optimize(
    primitive: &Primitive,
    draw_order: &DrawOrder,
    context: &PassContext<'_>,
) -> Result<Option<Primitive>, PostProcessError> {
    validate_topology(primitive, Some(context))?;
    let Some(indices) = primitive
        .indices
        .as_deref()
        .filter(|indices| !indices.is_empty())
    else {
        return Ok(None);
    };
    let vertex_count = primitive.positions.len();
    let mut order = VertexOrder::new(vertex_count)?;
    let mut remapped = reserved(indices.len())?;
    let corners = Rows::range(0..indices.len());
    remap_fetch(indices, corners, &mut order, &mut remapped, context)?;
    let candidate = if draw_order.requires_draw_order(primitive, context)? {
        None
    } else {
        let before = cache_misses(indices.iter().copied(), context)?;
        if before > order.vertices().len() {
            let faces = tipsify(indices, vertex_count, context)?;
            let corners = Rows::TriangleCorners(&faces);
            let after = cache_misses(corners.iter().map(|corner| indices[corner]), context)?;
            // The face count is fixed, so miss counts compare ACMR without rounding.
            (after < before).then_some(faces)
        } else {
            None
        }
    };

    let (corners, faces) = if let Some(faces) = &candidate {
        let corners = Rows::TriangleCorners(faces);
        remap_fetch(indices, corners, &mut order, &mut remapped, context)?;
        (corners, Rows::Mapped(faces))
    } else {
        (corners, Rows::range(0..primitive.face_count()))
    };
    // Unused source rows follow the draw order and keep their relative order.
    if order.vertices().len() < vertex_count {
        for vertex in 0..vertex_count {
            checkpoint(Some(context), vertex)?;
            order.index(vertex)?;
        }
    }
    if candidate.is_none() && order.vertices().iter().copied().eq(0..vertex_count) {
        return Ok(None);
    }
    VertexMap::Separate {
        vertices: order.vertices(),
        corners,
    }
    .remap_with_context(primitive, faces, Some(remapped), Some(context))
    .map(Some)
}

fn remap_fetch(
    indices: &[u32],
    corners: Rows<'_>,
    order: &mut VertexOrder,
    output: &mut Vec<u32>,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    order.truncate(0);
    output.clear();
    for (i, corner) in corners.iter().enumerate() {
        checkpoint(Some(context), i)?;
        output.push(order.index(indices[corner] as usize)?);
    }
    Ok(())
}

/// Visits triangle fans using Tipsify's vertex valence and FIFO timestamp priorities.
fn tipsify(
    indices: &[u32],
    vertex_count: usize,
    context: &PassContext<'_>,
) -> Result<Vec<usize>, PostProcessError> {
    let mut live = filled(vertex_count, 0usize)?;
    for (i, &index) in indices.iter().enumerate() {
        checkpoint(Some(context), i)?;
        live[index as usize] += 1;
    }
    let mut offsets = reserved(
        vertex_count
            .checked_add(1)
            .ok_or_else(|| PostProcessError::invalid("vertex adjacency offset count overflow"))?,
    )?;
    offsets.push(0);
    let mut offset = 0;
    for (vertex, degree) in live.iter_mut().enumerate() {
        checkpoint(Some(context), vertex)?;
        offset += std::mem::take(degree);
        offsets.push(offset);
    }
    let mut adjacent = filled(indices.len(), 0usize)?;
    for (i, &index) in indices.iter().enumerate() {
        checkpoint(Some(context), i)?;
        let vertex = index as usize;
        adjacent[offsets[vertex] + live[vertex]] = i / 3;
        live[vertex] += 1;
    }

    let face_count = indices.len() / 3;
    let mut emitted = filled(face_count, false)?;
    let mut order = reserved(face_count)?;
    let mut stamp = filled(vertex_count, 0usize)?;
    let mut dead_ends = Vec::new();
    let mut clock = CACHE_SIZE + 1;
    let mut next = indices.first().map(|&index| index as usize);
    let mut unvisited = 0..vertex_count;
    while let Some(vertex) = next {
        let recent = dead_ends.len();
        for (i, &face) in adjacent[offsets[vertex]..offsets[vertex + 1]]
            .iter()
            .enumerate()
        {
            checkpoint(Some(context), i)?;
            if std::mem::replace(&mut emitted[face], true) {
                continue;
            }
            order.push(face);
            dead_ends.try_reserve(3)?;
            for &index in &indices[3 * face..3 * face + 3] {
                let index = index as usize;
                live[index] -= 1;
                if live[index] != 0 {
                    dead_ends.push(index);
                }
                if clock - stamp[index] > CACHE_SIZE {
                    stamp[index] = clock;
                    clock += 1;
                }
            }
        }
        next = next_fan_vertex(&mut dead_ends, recent, &live, &stamp, clock, &mut unvisited);
    }
    debug_assert_eq!(order.len(), face_count);
    Ok(order)
}

fn next_fan_vertex(
    dead_ends: &mut Vec<usize>,
    recent: usize,
    live: &[usize],
    stamp: &[usize],
    clock: usize,
    unvisited: &mut Range<usize>,
) -> Option<usize> {
    dead_ends[recent..]
        .iter()
        .filter_map(|&index| {
            let age = clock - stamp[index];
            let degree = live[index];
            (degree != 0 && age.saturating_add(degree.saturating_mul(2)) <= CACHE_SIZE)
                .then_some((age, index))
        })
        .max_by_key(|&(age, _)| age)
        .map(|(_, index)| index)
        .or_else(|| std::iter::from_fn(|| dead_ends.pop()).find(|&index| live[index] != 0))
        .or_else(|| unvisited.find(|&index| live[index] != 0))
}

pub(super) fn cache_misses(
    indices: impl Iterator<Item = u32>,
    context: &PassContext<'_>,
) -> Result<usize, PostProcessError> {
    let mut cache = [0; CACHE_SIZE];
    let mut used = 0;
    let mut misses = 0;
    for (corner, index) in indices.enumerate() {
        checkpoint(Some(context), corner)?;
        let hit = cache[..used].iter().position(|&value| value == index);
        let shift = hit.unwrap_or(used.min(CACHE_SIZE - 1));
        cache.copy_within(..shift, 1);
        cache[0] = index;
        if hit.is_none() {
            used = (used + 1).min(CACHE_SIZE);
            misses += 1;
        }
    }
    Ok(misses)
}

#[cfg(test)]
mod tests {
    use super::{CACHE_SIZE, next_fan_vertex};

    #[test]
    fn ineligible_recent_vertices_are_consumed_by_dead_end_recovery() {
        let clock = CACHE_SIZE + 3;
        let live = [1, 1, 0, CACHE_SIZE];
        let stamp = [0, clock - 3, clock - 2, clock - 1];
        let mut dead_ends = vec![1, 3, 2];
        let mut unvisited = 0..live.len();

        let next = next_fan_vertex(&mut dead_ends, 1, &live, &stamp, clock, &mut unvisited);
        assert_eq!(next, Some(3));
        assert_eq!(dead_ends, [1]);

        let recent = dead_ends.len();
        let next = next_fan_vertex(&mut dead_ends, recent, &live, &stamp, clock, &mut unvisited);
        assert_eq!(next, Some(1));
        assert!(dead_ends.is_empty());
        assert_eq!(unvisited, 0..live.len());
    }
}
