use baozi_core::{Primitive, Scene};

use super::{ordered, vertex_map::reserved};
use crate::{
    PassContext, PostProcessError, PostProcessPass,
    util::{
        remap::{Rows, VertexMap, VertexOrder},
        topology::{checked_vertex, checkpoint, validate_topology},
    },
};

/// Improves indexed vertex fetch locality by laying out vertices in first-use order.
///
/// The pass preserves topology, corner and face order, and bounds. Unreferenced vertices
/// follow the referenced ones in their original relative order. Run it after passes that
/// reorder faces to lay out the vertices for the final draw order.
#[derive(Debug, Clone, Copy, Default)]
pub struct OptimizeVertexFetch;

impl PostProcessPass for OptimizeVertexFetch {
    fn name(&self) -> &'static str {
        "optimize_vertex_fetch"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        let workers = ordered::primitive_workers(context, &scene.meshes, |primitive| {
            if primitive
                .indices
                .as_ref()
                .is_some_and(|indices| !indices.is_empty())
            {
                ordered::rows(primitive)
            } else {
                0
            }
        });
        ordered::for_each(
            ordered::primitives(&mut scene.meshes),
            context,
            workers,
            |_, primitive, context, edit| {
                context.check_cancelled()?;
                *edit = reorder_vertices(primitive, context)?;
                Ok(())
            },
            ordered::replace,
        )?;
        context.check_cancelled()
    }
}

fn reorder_vertices(
    primitive: &Primitive,
    context: &PassContext<'_>,
) -> Result<Option<Primitive>, PostProcessError> {
    if primitive.indices.as_ref().is_none_or(Vec::is_empty) {
        return Ok(None);
    }
    let ctx = Some(context);
    validate_topology(primitive, ctx)?;
    if in_fetch_order(primitive, ctx)? {
        return Ok(None);
    }

    let vertex_count = primitive.positions.len();
    let corner_count = primitive.corner_count();
    let mut order = VertexOrder::new(vertex_count)?;
    let mut indices = reserved(corner_count)?;
    for corner in 0..corner_count {
        checkpoint(ctx, corner)?;
        indices.push(order.index(checked_vertex(primitive, corner)?)?);
    }
    if order.vertices().len() < vertex_count {
        // Previously assigned vertices keep their output slots.
        for vertex in 0..vertex_count {
            checkpoint(ctx, vertex)?;
            order.index(vertex)?;
        }
    }

    VertexMap::Separate {
        vertices: order.vertices(),
        corners: Rows::range(0..corner_count),
    }
    .remap_with_context(
        primitive,
        Rows::range(0..primitive.face_count()),
        Some(indices),
        ctx,
    )
    .map(Some)
}

fn in_fetch_order(
    primitive: &Primitive,
    ctx: Option<&PassContext<'_>>,
) -> Result<bool, PostProcessError> {
    // Already ordered indices introduce new vertices as a contiguous prefix.
    let mut next = 0;
    for corner in 0..primitive.corner_count() {
        checkpoint(ctx, corner)?;
        let vertex = checked_vertex(primitive, corner)?;
        if vertex > next {
            return Ok(false);
        }
        if vertex == next {
            next += 1;
        }
    }
    Ok(true)
}
