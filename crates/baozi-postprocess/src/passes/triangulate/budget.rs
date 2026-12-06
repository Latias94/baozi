use baozi_core::Primitive;

use super::super::attribute_remap::{RemapCounts, corner_face_buffer_bytes};
use crate::{PassContext, PostProcessBudget, PostProcessError, PostProcessErrorKind};

pub(super) fn preflight(
    primitive: &Primitive,
    corners: usize,
    largest_polygon: usize,
    budget: PostProcessBudget,
    ctx: &PassContext<'_>,
) -> Result<Option<usize>, PostProcessError> {
    // Triangulation only changes connectivity. Original position rows stay in place.
    let polygons = primitive.polygon_face_sizes.is_some();
    // Strips and fans already represent triangles. Expanding them only consumes memory.
    if polygons && corners > budget.max_indices {
        return Err(PostProcessErrorKind::LimitExceeded(format!(
            "triangulation requires {} triangles ({corners} indices), exceeding the output index limit of {}",
            corners / 3,
            budget.max_indices,
        ))
        .into());
    }
    if budget.max_memory_bytes == usize::MAX {
        return Ok(None);
    }
    let faces = corners / 3;
    let attribute_patch = if corners == 0 {
        0
    } else {
        corner_face_buffer_bytes(
            primitive,
            Some(RemapCounts {
                corners,
                faces: polygons.then_some(faces),
            }),
            ctx,
        )?
    };
    let indices = corners.saturating_mul(size_of::<u32>());
    let map_rows = if polygons {
        growing_rows(corners).saturating_add(growing_rows(faces))
    } else {
        corners
    };
    let maps = map_rows.saturating_mul(size_of::<usize>());
    let face_scratch = match largest_polygon {
        0 => 0,
        3 => 4 * size_of::<usize>(),
        // Budget projection, triangle output, and Earcut's hole-free node, sort, and split buffers.
        // Allow for old and new capacities during growth and the reusable point buffer.
        size => size.saturating_mul(768),
    };
    let needed = maps.saturating_add(face_scratch.max(indices.saturating_add(attribute_patch)));
    if needed > budget.max_memory_bytes {
        return Err(PostProcessErrorKind::LimitExceeded(format!(
            "triangulation memory budget exceeded ({needed} bytes needed, {} available)",
            budget.max_memory_bytes,
        ))
        .into());
    }
    Ok(Some(retained_bytes(primitive, ctx)?))
}

pub(super) fn settle_memory(
    primitive: &Primitive,
    before: Option<usize>,
    budget: &mut PostProcessBudget,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if let Some(before) = before {
        let added = retained_bytes(primitive, ctx)?.saturating_sub(before);
        budget.max_memory_bytes -= added;
    }
    Ok(())
}

fn retained_bytes(primitive: &Primitive, ctx: &PassContext<'_>) -> Result<usize, PostProcessError> {
    let connectivity = [&primitive.indices, &primitive.polygon_face_sizes]
        .into_iter()
        .flatten()
        .fold(0usize, |total, rows| {
            total.saturating_add(rows.capacity().saturating_mul(size_of::<u32>()))
        });
    Ok(connectivity.saturating_add(corner_face_buffer_bytes(primitive, None, ctx)?))
}

fn growing_rows(count: usize) -> usize {
    // Vec can grow geometrically, so a reallocation can briefly hold both capacities.
    count.saturating_mul(3).max(4 * usize::from(count != 0))
}
