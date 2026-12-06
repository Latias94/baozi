use baozi_core::{AttributeDomain, MaterialId, MaterialVariantId, MetadataMap, MetadataValue};

use super::super::attribute_remap::{RemapCounts, corner_face_buffer_bytes};
use super::{
    Column, MorphDelta, MorphKeyRow, PassContext, PostProcessBudget, PostProcessError,
    PostProcessErrorKind, Primitive, Scalars, VertexSource, checkpoint,
};

pub(super) fn is_bounded(budget: PostProcessBudget) -> bool {
    budget.max_vertices != usize::MAX
        || budget.max_indices != usize::MAX
        || budget.max_memory_bytes != usize::MAX
}

pub(super) fn column_count(primitive: &Primitive) -> usize {
    1 + usize::from(primitive.normals.is_some())
        + usize::from(primitive.bitangents.is_some())
        + usize::from(primitive.tangents.is_some())
        + primitive.texcoords.len()
        + primitive.colors.len()
        + primitive.custom_attributes.len()
}

pub(super) fn charge_columns(
    budget: &mut PostProcessBudget,
    primitive: &Primitive,
) -> Result<(), PostProcessError> {
    if budget.max_memory_bytes != usize::MAX {
        charge(budget, column_count(primitive), size_of::<Column<'_>>())?;
    }
    Ok(())
}

pub(super) fn charge_working_buffers(
    budget: &mut PostProcessBudget,
    primitive: &Primitive,
    promote: bool,
    indices: usize,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if budget.max_memory_bytes == usize::MAX {
        return Ok(());
    }
    let input = primitive.positions.len();
    let output = budget
        .max_vertices
        .min(if promote { indices } else { indices.min(input) });

    // Include overlap between old and new hash tables and vectors during growth.
    let key_bytes = 4 * (size_of::<(u64, u32)>() + size_of::<(u64, Vec<u32>)>() + size_of::<u32>());
    charge(
        budget,
        output.max(usize::from(output != 0) * 4),
        key_bytes + 3 * size_of::<VertexSource>(),
    )?;
    charge(budget, input, size_of::<u32>() + size_of::<bool>())?;
    if promote {
        charge_indices(budget, indices)?;
        charge(
            budget,
            indices.max(usize::from(indices != 0) * 4),
            4 * size_of::<(usize, u32)>(),
        )?;
    }

    let mut sparse_offsets = false;
    for delta in morph_streams(primitive, ctx) {
        match delta? {
            MorphDelta::Dense(_) => {
                charge(budget, 4, 3 * size_of::<(usize, &[[f32; 3]])>())?;
            }
            MorphDelta::Sparse { indices, .. } if !indices.is_empty() => {
                if !sparse_offsets {
                    charge(budget, input.saturating_add(1), size_of::<usize>())?;
                    sparse_offsets = true;
                }
                charge(budget, 4, 3 * size_of::<(usize, &[u32], &[[f32; 3]])>())?;
                charge(budget, indices.len(), size_of::<MorphKeyRow>())?;
            }
            MorphDelta::Sparse { .. } => {}
            _ => return Err(unsupported_morph()),
        }
    }
    Ok(())
}

pub(super) fn charge_indices(
    budget: &mut PostProcessBudget,
    count: usize,
) -> Result<(), PostProcessError> {
    charge(budget, count, size_of::<u32>())
}

pub(super) fn charge_replacement(
    budget: &mut PostProcessBudget,
    source: &Primitive,
    columns: &[Column<'_>],
    vertices: usize,
    promote: bool,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if budget.max_memory_bytes == usize::MAX {
        return Ok(());
    }
    for (index, column) in columns.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let rows = if promote || column.domain == AttributeDomain::Vertex {
            vertices
        } else {
            source.domain_len(column.domain)
        };
        charge_column(budget, column, rows)?;
    }
    if let Some(skin) = &source.influences {
        let entries = if promote {
            let mut widest = 0;
            for (index, row) in skin.offsets.windows(2).enumerate() {
                checkpoint(Some(ctx), index)?;
                widest = widest.max(row[1].saturating_sub(row[0]) as usize);
            }
            vertices.saturating_mul(widest)
        } else {
            skin.joints.len()
        };
        charge_indices(budget, vertices.saturating_add(1))?;
        charge(
            budget,
            entries.max(usize::from(entries != 0) * 4),
            3 * size_of::<(u32, f32)>(),
        )?;
    }
    for delta in morph_streams(source, ctx) {
        match delta? {
            MorphDelta::Dense(_) => charge(budget, vertices, size_of::<[f32; 3]>())?,
            MorphDelta::Sparse { indices, .. } => {
                let rows = if promote {
                    vertices
                } else {
                    vertices.min(indices.len())
                };
                if !indices.is_empty() && rows != 0 {
                    charge(budget, rows.max(4), 3 * size_of::<(u32, [f32; 3])>())?;
                }
            }
            _ => return Err(unsupported_morph()),
        }
    }
    charge_descriptors(budget, source, ctx)
}

pub(super) fn charge_clone(
    budget: &mut PostProcessBudget,
    source: &Primitive,
    columns: &[Column<'_>],
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if budget.max_memory_bytes == usize::MAX {
        return Ok(());
    }
    for (index, column) in columns.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        charge_column(budget, column, source.domain_len(column.domain))?;
    }
    if let Some(indices) = &source.indices {
        charge_indices(budget, indices.len())?;
    }
    if let Some(skin) = &source.influences {
        charge_indices(budget, skin.offsets.len())?;
        charge_indices(budget, skin.joints.len())?;
        charge(budget, skin.weights.len(), size_of::<f32>())?;
    }
    for delta in morph_streams(source, ctx) {
        let values = match delta? {
            MorphDelta::Dense(values) => values,
            MorphDelta::Sparse { indices, values } => {
                charge_indices(budget, indices.len())?;
                values
            }
            _ => return Err(unsupported_morph()),
        };
        charge(budget, values.len(), size_of::<[f32; 3]>())?;
    }
    charge_descriptors(budget, source, ctx)
}

pub(super) fn charge_strip_copy(
    budget: &mut PostProcessBudget,
    source: &Primitive,
    columns: &[Column<'_>],
    indices: usize,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if budget.max_memory_bytes == usize::MAX {
        return Ok(());
    }
    // Corner/face promotion of a strip needs an expanded intermediate primitive.
    charge_clone(budget, source, columns, ctx)?;
    charge_columns(budget, source)?;
    charge(budget, indices, size_of::<usize>())?;
    charge_indices(budget, indices)?;
    let attrs = corner_face_buffer_bytes(
        source,
        Some(RemapCounts {
            corners: indices,
            faces: None,
        }),
        ctx,
    )?;
    charge(budget, attrs, 1)
}

fn charge_column(
    budget: &mut PostProcessBudget,
    column: &Column<'_>,
    rows: usize,
) -> Result<(), PostProcessError> {
    let scalar_bytes = match column.values {
        Scalars::F64(_) => size_of::<f64>(),
        _ => size_of::<u32>(),
    };
    charge(budget, rows, column.lanes.saturating_mul(scalar_bytes))
}

fn morph_streams<'a>(
    source: &'a Primitive,
    ctx: &'a PassContext<'_>,
) -> impl Iterator<Item = Result<&'a MorphDelta, PostProcessError>> {
    source
        .morph_deltas
        .iter()
        .flat_map(|target| [&target.positions, &target.normals, &target.tangents])
        .enumerate()
        .filter_map(move |(index, delta)| {
            if let Err(error) = checkpoint(Some(ctx), index) {
                Some(Err(error))
            } else {
                delta.as_ref().map(Ok)
            }
        })
}

fn unsupported_morph() -> PostProcessError {
    PostProcessError::invalid("unsupported morph delta encoding")
}

fn charge_descriptors(
    budget: &mut PostProcessBudget,
    source: &Primitive,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    for rows in [&source.polygon_face_sizes, &source.smoothing_groups]
        .into_iter()
        .flatten()
    {
        charge_indices(budget, rows.len())?;
    }
    charge(
        budget,
        source.morph_deltas.len(),
        size_of::<baozi_core::MorphTargetDeltas>(),
    )?;
    charge(
        budget,
        source.material_variants.len(),
        size_of::<(MaterialVariantId, MaterialId)>(),
    )?;
    charge_channels(budget, source, ctx)?;
    charge_metadata(budget, &source.metadata, ctx)
}

fn charge_channels(
    budget: &mut PostProcessBudget,
    primitive: &Primitive,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    charge(
        budget,
        primitive.texcoords.len(),
        size_of::<baozi_core::TexcoordChannel>(),
    )?;
    charge(
        budget,
        primitive.colors.len(),
        size_of::<baozi_core::ColorChannel>(),
    )?;
    charge(
        budget,
        primitive.custom_attributes.len(),
        size_of::<baozi_core::CustomAttribute>(),
    )?;
    let names = primitive
        .texcoords
        .iter()
        .filter_map(|attribute| attribute.name.as_deref())
        .chain(
            primitive
                .colors
                .iter()
                .filter_map(|attribute| attribute.name.as_deref()),
        )
        .chain(
            primitive
                .custom_attributes
                .iter()
                .map(|attribute| attribute.name.as_str()),
        );
    for (index, name) in names.enumerate() {
        checkpoint(Some(ctx), index)?;
        charge(budget, name.len(), 1)?;
    }
    Ok(())
}

fn charge_metadata(
    budget: &mut PostProcessBudget,
    map: &MetadataMap,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    // A sparse B-tree can allocate a node with room for several entries at once.
    charge(budget, map.len(), 16 * size_of::<(String, MetadataValue)>())?;
    for (index, (key, value)) in map.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        charge(budget, key.len(), 1)?;
        charge_metadata_value(budget, value, ctx)?;
    }
    Ok(())
}

fn charge_metadata_value(
    budget: &mut PostProcessBudget,
    value: &MetadataValue,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    match value {
        MetadataValue::String(text) => charge(budget, text.len(), 1),
        MetadataValue::Bytes(bytes) => charge(budget, bytes.len(), 1),
        MetadataValue::Mat4(_) => charge(budget, 16, size_of::<f32>()),
        MetadataValue::Map(map) => charge_metadata(budget, map, ctx),
        MetadataValue::Array(values) => {
            charge(budget, values.len(), size_of::<MetadataValue>())?;
            for (index, value) in values.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                charge_metadata_value(budget, value, ctx)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn charge(
    budget: &mut PostProcessBudget,
    count: usize,
    stride: usize,
) -> Result<(), PostProcessError> {
    if budget.max_memory_bytes == usize::MAX {
        return Ok(());
    }
    let needed = count.saturating_mul(stride);
    budget.max_memory_bytes = budget.max_memory_bytes.checked_sub(needed).ok_or_else(|| {
        PostProcessErrorKind::LimitExceeded(format!(
            "vertex welding memory budget exceeded ({needed} bytes needed, {} available)",
            budget.max_memory_bytes,
        ))
    })?;
    Ok(())
}
