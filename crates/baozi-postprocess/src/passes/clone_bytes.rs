use baozi_core::{LogicalMesh, MetadataMap, MetadataValue, MorphDelta, Primitive, TexcoordValues};

use crate::{PostProcessError, PostProcessErrorKind};

fn exhausted(resource: &str) -> PostProcessError {
    PostProcessErrorKind::LimitExceeded(format!("mesh clone {resource} budget exceeded")).into()
}

fn add(left: usize, right: usize) -> Result<usize, PostProcessError> {
    left.checked_add(right).ok_or_else(|| exhausted("memory"))
}

fn bytes<T>(count: usize) -> Result<usize, PostProcessError> {
    count
        .checked_mul(size_of::<T>())
        .ok_or_else(|| exhausted("memory"))
}

pub(super) fn mesh(
    source: &LogicalMesh,
    step: &impl Fn() -> Result<(), PostProcessError>,
) -> Result<usize, PostProcessError> {
    let mut total = bytes::<Primitive>(source.primitives.len())?;
    total = add(total, source.name.as_ref().map_or(0, String::len))?;
    total = add(
        total,
        bytes::<baozi_core::MorphTargetInfo>(source.morph_targets.len())?,
    )?;
    total = add(total, bytes::<f32>(source.default_morph_weights.len())?)?;
    total = add(total, metadata(&source.metadata, step)?)?;
    for target in &source.morph_targets {
        step()?;
        total = add(total, target.name.as_ref().map_or(0, String::len))?;
        total = add(total, metadata(&target.metadata, step)?)?;
    }
    for primitive in &source.primitives {
        step()?;
        total = add(total, primitive_bytes(primitive, step)?)?;
    }
    Ok(total)
}

fn primitive_bytes(
    p: &Primitive,
    step: &impl Fn() -> Result<(), PostProcessError>,
) -> Result<usize, PostProcessError> {
    let mut total = bytes::<[f64; 3]>(p.positions.len())?;
    for rows in [&p.indices, &p.polygon_face_sizes, &p.smoothing_groups]
        .into_iter()
        .flatten()
    {
        total = add(total, bytes::<u32>(rows.len())?)?;
    }
    if let Some(rows) = &p.normals {
        total = add(total, bytes::<[f32; 3]>(rows.values.len())?)?;
    }
    if let Some(rows) = &p.bitangents {
        total = add(total, bytes::<[f32; 3]>(rows.values.len())?)?;
    }
    if let Some(rows) = &p.tangents {
        total = add(total, bytes::<[f32; 4]>(rows.values.len())?)?;
    }
    total = add(
        total,
        bytes::<(baozi_core::MaterialVariantId, baozi_core::MaterialId)>(
            p.material_variants.len(),
        )?,
    )?;
    total = add(
        total,
        bytes::<baozi_core::TexcoordChannel>(p.texcoords.len())?,
    )?;
    for channel in &p.texcoords {
        step()?;
        let rows = match &channel.values {
            TexcoordValues::Vec2(rows) => bytes::<[f32; 2]>(rows.len())?,
            _ => bytes::<[f32; 3]>(channel.values.len())?,
        };
        total = add(
            total,
            add(rows, channel.name.as_ref().map_or(0, String::len))?,
        )?;
    }
    total = add(total, bytes::<baozi_core::ColorChannel>(p.colors.len())?)?;
    for channel in &p.colors {
        step()?;
        total = add(total, bytes::<[f32; 4]>(channel.values.len())?)?;
        total = add(total, channel.name.as_ref().map_or(0, String::len))?;
    }
    total = add(
        total,
        bytes::<baozi_core::CustomAttribute>(p.custom_attributes.len())?,
    )?;
    for attribute in &p.custom_attributes {
        step()?;
        total = add(total, bytes::<f64>(attribute.data.len())?)?;
        total = add(total, attribute.name.len())?;
    }
    if let Some(rows) = &p.influences {
        total = add(total, bytes::<u32>(rows.offsets.len())?)?;
        total = add(total, bytes::<u32>(rows.joints.len())?)?;
        total = add(total, bytes::<f32>(rows.weights.len())?)?;
    }
    total = add(
        total,
        bytes::<baozi_core::MorphTargetDeltas>(p.morph_deltas.len())?,
    )?;
    for target in &p.morph_deltas {
        step()?;
        for delta in [&target.positions, &target.normals, &target.tangents]
            .into_iter()
            .flatten()
        {
            let rows = match delta {
                MorphDelta::Dense(rows) => bytes::<[f32; 3]>(rows.len())?,
                MorphDelta::Sparse { indices, values } => add(
                    bytes::<u32>(indices.len())?,
                    bytes::<[f32; 3]>(values.len())?,
                )?,
                _ => return Err(PostProcessError::invalid("unsupported morph delta layout")),
            };
            total = add(total, rows)?;
        }
    }
    add(total, metadata(&p.metadata, step)?)
}

pub(super) fn metadata(
    map: &MetadataMap,
    step: &impl Fn() -> Result<(), PostProcessError>,
) -> Result<usize, PostProcessError> {
    fn map_bytes(
        map: &MetadataMap,
        depth: usize,
        step: &impl Fn() -> Result<(), PostProcessError>,
    ) -> Result<usize, PostProcessError> {
        // BTree nodes hold keys, payloads, links, and unused slots. Budget for the least dense nodes.
        let mut total = bytes::<[u8; 256]>(map.len())?;
        for (key, value) in map {
            total = add(total, add(key.len(), value_bytes(value, depth, step)?)?)?;
        }
        Ok(total)
    }
    fn value_bytes(
        value: &MetadataValue,
        depth: usize,
        step: &impl Fn() -> Result<(), PostProcessError>,
    ) -> Result<usize, PostProcessError> {
        step()?;
        if depth == 128 {
            return Err(exhausted("metadata nesting"));
        }
        Ok(match value {
            MetadataValue::String(value) => value.len(),
            MetadataValue::Bytes(value) => value.len(),
            MetadataValue::Mat4(_) => size_of::<[[f32; 4]; 4]>(),
            MetadataValue::Map(map) => map_bytes(map, depth + 1, step)?,
            MetadataValue::Array(values) => {
                let mut total = bytes::<MetadataValue>(values.len())?;
                for value in values {
                    total = add(total, value_bytes(value, depth + 1, step)?)?;
                }
                total
            }
            _ => 0,
        })
    }
    map_bytes(map, 0, step)
}
