use baozi_core::{AttributeDomain, MaterialId, MaterialVariantId, MetadataMap, MetadataValue};

use super::{
    Column, MorphDelta, MorphKeyRow, PassContext, PostProcessBudget, PostProcessError,
    PostProcessErrorKind, Primitive, Scalars, VertexSource, checkpoint, is_strip,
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

pub(super) fn charge_buffers(
    budget: &mut PostProcessBudget,
    primitive: &Primitive,
    columns: &[Column<'_>],
    indices: usize,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if budget.max_memory_bytes == usize::MAX {
        return Ok(());
    }
    let input = primitive.positions.len();
    let promote = columns
        .iter()
        .any(|column| column.domain != AttributeDomain::Vertex);
    let lower = promote && is_strip(primitive.topology);
    let output = budget
        .max_vertices
        .min(indices)
        .min(if promote { indices } else { input });
    let faces = primitive.face_count();

    // Include room for overlapping old and new capacities during hash table and vector growth.
    let key_bytes = 4 * (size_of::<(u64, u32)>() + size_of::<(u64, Vec<u32>)>() + size_of::<u32>());
    charge(budget, output, key_bytes + 3 * size_of::<VertexSource>())?;
    charge(budget, input, size_of::<u32>() + size_of::<bool>())?;
    charge(budget, indices, size_of::<u32>())?;
    if lower {
        charge_columns(budget, primitive)?;
        charge(budget, primitive.corner_count(), size_of::<u32>())?;
        charge(budget, indices, size_of::<usize>() + size_of::<u32>())?;
    }

    for (index, column) in columns.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let scalar_bytes = match column.values {
            Scalars::F64(_) => size_of::<f64>(),
            _ => size_of::<u32>(),
        };
        let row_bytes = column.lanes.saturating_mul(scalar_bytes);
        charge(budget, output, row_bytes)?;
        if lower {
            charge(budget, primitive.domain_len(column.domain), row_bytes)?;
            if column.domain != AttributeDomain::Vertex {
                let remapped = if column.domain == AttributeDomain::Face {
                    faces
                } else {
                    indices
                };
                charge(budget, remapped, row_bytes)?;
            }
        }
    }
    if primitive.polygon_face_sizes.is_some() {
        charge(budget, faces, size_of::<u32>())?;
    }
    if primitive.smoothing_groups.is_some() {
        charge(budget, faces, size_of::<u32>() * if lower { 3 } else { 1 })?;
    }

    if let Some(skin) = &primitive.influences {
        let entries = if promote {
            let mut widest = 0;
            for (index, row) in skin.offsets.windows(2).enumerate() {
                checkpoint(Some(ctx), index)?;
                widest = widest.max(row[1].saturating_sub(row[0]) as usize);
            }
            output.saturating_mul(widest)
        } else {
            skin.joints.len()
        };
        charge(budget, output.saturating_add(1), size_of::<u32>())?;
        charge(budget, entries, 3 * size_of::<(u32, f32)>())?;
        if lower {
            charge(budget, skin.offsets.len(), size_of::<u32>())?;
            charge(budget, skin.joints.len(), size_of::<u32>())?;
            charge(budget, skin.weights.len(), size_of::<f32>())?;
        }
    }

    let copies = if lower { 2 } else { 1 };
    charge(
        budget,
        primitive.morph_deltas.len(),
        copies * size_of::<baozi_core::MorphTargetDeltas>(),
    )?;
    let mut sparse_offsets = false;
    for (index, target) in primitive.morph_deltas.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        for delta in [&target.positions, &target.normals, &target.tangents]
            .into_iter()
            .flatten()
        {
            match delta {
                MorphDelta::Dense(values) => {
                    charge(budget, 1, 3 * size_of::<(usize, &[[f32; 3]])>())?;
                    charge(budget, output, size_of::<[f32; 3]>())?;
                    if lower {
                        charge(budget, values.len(), size_of::<[f32; 3]>())?;
                    }
                }
                MorphDelta::Sparse { indices, values } => {
                    if !indices.is_empty() {
                        if !sparse_offsets {
                            charge(budget, input.saturating_add(1), size_of::<usize>())?;
                            sparse_offsets = true;
                        }
                        charge(budget, 1, 3 * size_of::<(usize, &[u32], &[[f32; 3]])>())?;
                        charge(budget, indices.len(), size_of::<MorphKeyRow>())?;
                        let rows = if promote {
                            output
                        } else {
                            output.min(indices.len())
                        };
                        charge(budget, rows, 3 * size_of::<(u32, [f32; 3])>())?;
                    }
                    if lower {
                        charge(budget, indices.len(), size_of::<u32>())?;
                        charge(budget, values.len(), size_of::<[f32; 3]>())?;
                    }
                }
                _ => {
                    return Err(PostProcessError::invalid(
                        "unsupported morph delta encoding",
                    ));
                }
            }
        }
    }
    charge(
        budget,
        primitive.material_variants.len(),
        copies * size_of::<(MaterialVariantId, MaterialId)>(),
    )?;
    charge_channels(budget, primitive, copies, ctx)?;
    for _ in 0..copies {
        charge_metadata(budget, &primitive.metadata, ctx)?;
    }
    Ok(())
}

fn charge_channels(
    budget: &mut PostProcessBudget,
    primitive: &Primitive,
    copies: usize,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    charge(
        budget,
        primitive.texcoords.len(),
        copies * size_of::<baozi_core::TexcoordChannel>(),
    )?;
    charge(
        budget,
        primitive.colors.len(),
        copies * size_of::<baozi_core::ColorChannel>(),
    )?;
    charge(
        budget,
        primitive.custom_attributes.len(),
        copies * size_of::<baozi_core::CustomAttribute>(),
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
        charge(budget, name.len(), copies)?;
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
    let needed = count.saturating_mul(stride);
    budget.max_memory_bytes = budget.max_memory_bytes.checked_sub(needed).ok_or_else(|| {
        PostProcessErrorKind::LimitExceeded(format!(
            "vertex welding memory budget exceeded ({needed} bytes needed, {} available)",
            budget.max_memory_bytes,
        ))
    })?;
    Ok(())
}
