use baozi_core::{
    LogicalMesh, Material, MetadataMap, MetadataValue, MorphDelta, Primitive, TexcoordValues,
};

use crate::PostProcessError;

use super::budget::{Work, add, bytes, exhausted};

pub(super) fn mesh(source: &LogicalMesh, work: &Work<'_, '_>) -> Result<(), PostProcessError> {
    let mut total = bytes::<Primitive>(source.primitives.len())?;
    total = add(total, source.name.as_ref().map_or(0, String::len))?;
    total = add(
        total,
        bytes::<baozi_core::MorphTargetInfo>(source.morph_targets.len())?,
    )?;
    total = add(total, bytes::<f32>(source.default_morph_weights.len())?)?;
    total = add(total, metadata(&source.metadata, work)?)?;
    for target in &source.morph_targets {
        work.step()?;
        total = add(total, target.name.as_ref().map_or(0, String::len))?;
        total = add(total, metadata(&target.metadata, work)?)?;
    }
    for primitive in &source.primitives {
        work.step()?;
        total = add(total, primitive_bytes(primitive, work)?)?;
    }
    work.charge(total)?.retain();
    Ok(())
}

fn primitive_bytes(p: &Primitive, work: &Work<'_, '_>) -> Result<usize, PostProcessError> {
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
        work.step()?;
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
        work.step()?;
        total = add(total, bytes::<[f32; 4]>(channel.values.len())?)?;
        total = add(total, channel.name.as_ref().map_or(0, String::len))?;
    }
    total = add(
        total,
        bytes::<baozi_core::CustomAttribute>(p.custom_attributes.len())?,
    )?;
    for attribute in &p.custom_attributes {
        work.step()?;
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
        work.step()?;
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
    add(total, metadata(&p.metadata, work)?)
}

pub(super) fn material(source: &Material, work: &Work<'_, '_>) -> Result<(), PostProcessError> {
    let mut total = source.name.as_ref().map_or(0, String::len);
    if let baozi_core::ShadingModel::Custom(name) = &source.shading_model {
        total = add(total, name.len())?;
    }
    // Account for the cloned old slots and space for replacement slots during reserve.
    let old_slots = source.bindings.len();
    let peak_slots = add(old_slots, add(old_slots, 3)?)?;
    total = add(total, bytes::<baozi_core::TextureBinding>(peak_slots)?)?;
    total = add(total, metadata(&source.metadata, work)?)?;
    work.charge(total)?.retain();
    Ok(())
}

pub(super) fn metadata(map: &MetadataMap, work: &Work<'_, '_>) -> Result<usize, PostProcessError> {
    fn map_bytes(
        map: &MetadataMap,
        depth: usize,
        work: &Work<'_, '_>,
    ) -> Result<usize, PostProcessError> {
        // BTree nodes hold keys, payloads, links, and unused slots. Budget for the least dense nodes.
        let mut total = bytes::<[u8; 256]>(map.len())?;
        for (key, value) in map {
            total = add(total, add(key.len(), value_bytes(value, depth, work)?)?)?;
        }
        Ok(total)
    }
    fn value_bytes(
        value: &MetadataValue,
        depth: usize,
        work: &Work<'_, '_>,
    ) -> Result<usize, PostProcessError> {
        work.step()?;
        if depth == 128 {
            return Err(exhausted("metadata nesting"));
        }
        Ok(match value {
            MetadataValue::String(value) => value.len(),
            MetadataValue::Bytes(value) => value.len(),
            MetadataValue::Mat4(_) => size_of::<[[f32; 4]; 4]>(),
            MetadataValue::Map(map) => map_bytes(map, depth + 1, work)?,
            MetadataValue::Array(values) => {
                let mut total = bytes::<MetadataValue>(values.len())?;
                for value in values {
                    total = add(total, value_bytes(value, depth + 1, work)?)?;
                }
                total
            }
            _ => 0,
        })
    }
    map_bytes(map, 0, work)
}
