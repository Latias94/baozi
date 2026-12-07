use std::{borrow::Cow, collections::HashMap};

use baozi_core::{
    InfluenceRows, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo, Primitive,
};
use serde_json::{Map, Value, json};

use super::super::{Builder, CHECK_ROWS, VERTEX_BUFFER, bounds, invalid, map_in_chunks};
use baozi_export::ExportError;

pub(super) fn morph_targets(
    builder: &mut Builder<'_, '_>,
    deltas: &[MorphTargetDeltas],
    info: &[MorphTargetInfo],
    positions: &[[f32; 3]],
    normals: Option<&[[f32; 3]]>,
    tangents: Option<&[[f32; 4]]>,
) -> Result<Vec<Value>, ExportError> {
    let mut targets = Vec::new();
    for (target, info) in deltas.iter().zip(info) {
        let mut attributes = Map::new();
        for (name, delta) in [
            ("POSITION", &target.positions),
            ("NORMAL", &target.normals),
            ("TANGENT", &target.tangents),
        ] {
            let Some(delta) = delta else { continue };
            if (name == "NORMAL" && normals.is_none()) || (name == "TANGENT" && tangents.is_none())
            {
                continue;
            }
            let base = |index: usize| match name {
                "POSITION" => positions[index],
                "NORMAL" => normals.expect("normal base")[index],
                _ => tangents.expect("tangent base")[index][..3]
                    .try_into()
                    .expect("three tangent lanes"),
            };
            if let Some(index) = write_morph(
                builder,
                delta,
                positions.len(),
                info.mode,
                base,
                name == "POSITION",
            )? {
                attributes.insert(name.into(), json!(index));
            }
        }
        if attributes.is_empty() {
            // A glTF morph target object must specify at least one attribute.
            let mut zeros =
                json!({"componentType": 5126, "count": positions.len(), "type": "VEC3"});
            bounds::<3>(builder.ctx, &mut zeros, &[], true)?;
            attributes.insert("POSITION".into(), json!(builder.accessor(zeros)));
        }
        targets.push(Value::Object(attributes));
    }
    Ok(targets)
}

pub(super) fn write_weights(
    builder: &mut Builder<'_, '_>,
    primitive: &Primitive,
    attributes: &mut Map<String, Value>,
) -> Result<(), ExportError> {
    let rows = primitive.influences.as_ref();
    if rows.is_none() {
        builder.ctx.warn_loss("gltf.missing_skin_weights", "glTF requires skin weights on every primitive of a skinned mesh; assigned missing weights to joint zero")?;
    }
    let vertices = primitive.positions.len();
    let mut offsets = Vec::with_capacity(vertices + 1);
    let mut influences = Vec::new();
    let mut combined = Vec::<(u16, f64)>::new();
    let mut max_count = 0;
    let mut repair = false;
    let mut seen = HashMap::new();
    offsets.push(0);
    for vertex in 0..vertices {
        builder.ctx.check_cancelled()?;
        let (joints, weights) = rows
            .and_then(|rows: &InfluenceRows| rows.row(vertex))
            .unwrap_or_default();
        combined.clear();
        seen.clear();
        for (&joint, &weight) in joints
            .iter()
            .zip(weights)
            .filter(|&(_, &weight)| weight > 0.0)
        {
            let Ok(joint) = u16::try_from(joint) else {
                builder.ctx.warn_loss("gltf.skin_joint_range", "glTF joint attributes are limited to 16-bit indices; omitted larger influences")?;
                continue;
            };
            if let Some(&index) = seen.get(&joint) {
                let value: &mut (u16, f64) = &mut combined[index];
                value.1 += f64::from(weight);
            } else {
                seen.insert(joint, combined.len());
                combined.push((joint, f64::from(weight)));
            }
        }
        if combined.is_empty() {
            repair |= rows.is_some();
            combined.push((0, 1.0));
        }
        let sum: f64 = combined.iter().map(|&(_, weight)| weight).sum();
        if (sum - 1.0).abs() > 4.0 * f64::from(f32::EPSILON) {
            builder.ctx.warn_loss(
                "gltf.skin_weight_sum",
                "glTF skin weights must sum to one; normalized the affected rows",
            )?;
        }
        influences.extend(combined.iter().map(|&(joint, weight)| {
            let normalized = (weight / sum) as f32;
            (if normalized != 0.0 { joint } else { 0 }, normalized)
        }));
        max_count = max_count.max(combined.len());
        offsets.push(influences.len());
    }
    if repair {
        builder.ctx.warn_loss(
            "gltf.empty_skin_weights",
            "glTF needs a nonzero weight sum; assigned unweighted vertices to joint zero",
        )?;
    }
    let sets = max_count.div_ceil(4);
    let byte_count = vertices
        .checked_mul(24)
        .and_then(|size| size.checked_mul(sets));
    if byte_count
        .and_then(|size| size.checked_add(builder.bin.len()))
        .is_none_or(|size| u32::try_from(size).is_err())
    {
        return Err(invalid(
            "glTF skin attributes exceed the 32-bit buffer range",
        ));
    }
    for set in 0..sets {
        let rows = offsets.windows(2).flat_map(|offset| {
            let row = &influences[offset[0]..offset[1]];
            (set * 4..set * 4 + 4).map(|lane| row.get(lane).copied().unwrap_or_default())
        });
        let joints =
            builder.write_view(vertices * 8, Some(VERTEX_BUFFER), Some(8), |bin, ctx| {
                for (index, (joint, _)) in rows.clone().enumerate() {
                    if index % 1024 == 0 {
                        ctx.check_cancelled()?;
                    }
                    bin.extend_from_slice(&joint.to_le_bytes());
                }
                Ok(())
            })?;
        let weights =
            builder.write_view(vertices * 16, Some(VERTEX_BUFFER), Some(16), |bin, ctx| {
                for (index, (_, weight)) in rows.enumerate() {
                    if index % 1024 == 0 {
                        ctx.check_cancelled()?;
                    }
                    bin.extend_from_slice(&weight.to_le_bytes());
                }
                Ok(())
            })?;
        for (semantic, view, component) in [("JOINTS", joints, 5123), ("WEIGHTS", weights, 5126)] {
            let accessor = builder.accessor(json!({"bufferView": view, "componentType": component, "count": vertices, "type": "VEC4"}));
            attributes.insert(format!("{semantic}_{set}"), json!(accessor));
        }
    }
    Ok(())
}

fn write_morph(
    builder: &mut Builder<'_, '_>,
    delta: &MorphDelta,
    vertices: usize,
    mode: MorphMode,
    base: impl Fn(usize) -> [f32; 3],
    with_bounds: bool,
) -> Result<Option<usize>, ExportError> {
    let absolute = match mode {
        MorphMode::Relative => false,
        MorphMode::Absolute => true,
        _ => {
            builder.ctx.warn_loss(
                "gltf.morph_mode",
                "glTF omits morph deltas with an unsupported mode",
            )?;
            return Ok(None);
        }
    };
    let mut rounded = false;
    let mut relative = |index: usize, row: [f32; 3]| {
        let base = base(index);
        std::array::from_fn(|lane| {
            let value = row[lane] - base[lane];
            rounded |= f64::from(value) + f64::from(base[lane]) != f64::from(row[lane]);
            value.clamp(-f32::MAX, f32::MAX)
        })
    };
    let mut accessor = match delta {
        MorphDelta::Dense(values) => {
            let values = if !absolute {
                Cow::Borrowed(values.as_slice())
            } else {
                Cow::Owned(map_in_chunks(
                    builder.ctx,
                    values.iter().enumerate(),
                    CHECK_ROWS,
                    |(index, &value)| relative(index, value),
                )?)
            };
            let mut accessor = builder.f32_rows(&values, "VEC3", Some(VERTEX_BUFFER))?;
            if with_bounds {
                bounds(builder.ctx, &mut accessor, &values, false)?;
            }
            accessor
        }
        MorphDelta::Sparse { indices, values } => {
            let mut accessor = json!({"componentType": 5126, "count": vertices, "type": "VEC3"});
            let values = if !absolute {
                Cow::Borrowed(values.as_slice())
            } else {
                Cow::Owned(map_in_chunks(
                    builder.ctx,
                    indices.iter().zip(values),
                    CHECK_ROWS,
                    |(&index, &value)| relative(index as usize, value),
                )?)
            };
            if !indices.is_empty() {
                let index_bytes = builder.write_view(
                    indices
                        .len()
                        .checked_mul(4)
                        .ok_or_else(|| invalid("glTF sparse indices exceed addressable memory"))?,
                    None,
                    None,
                    |output, ctx| {
                        for chunk in indices.chunks(CHECK_ROWS) {
                            ctx.check_cancelled()?;
                            for index in chunk {
                                output.extend_from_slice(&index.to_le_bytes());
                            }
                        }
                        Ok(())
                    },
                )?;
                let value_accessor = builder.f32_rows(&values, "VEC3", None)?;
                accessor["sparse"] = json!({"count": indices.len(), "indices": {"bufferView": index_bytes, "componentType": 5125}, "values": {"bufferView": value_accessor["bufferView"]}});
            }
            if with_bounds {
                bounds(
                    builder.ctx,
                    &mut accessor,
                    &values,
                    indices.len() < vertices,
                )?;
            }
            accessor
        }
        _ => {
            builder.ctx.warn_loss(
                "gltf.morph_delta",
                "glTF omits unsupported morph delta encodings",
            )?;
            return Ok(None);
        }
    };
    if rounded {
        builder.ctx.warn_loss(
            "gltf.morph_precision",
            "an absolute morph target was rounded to a relative 32-bit offset",
        )?;
    }
    // An all-zero target uses the implicit zero initialization of an accessor.
    if with_bounds && accessor.get("min").is_none() {
        bounds::<3>(builder.ctx, &mut accessor, &[], true)?;
    }
    Ok(Some(builder.accessor(accessor)))
}

#[cfg(test)]
mod tests {
    use baozi_export::ExportErrorKind;

    use super::*;
    use crate::{GltfCompression, RegisteredExtensions, ResourceIndices, tests::with_context};

    #[test]
    fn absolute_morph_preprocessing_stops_before_next_chunk() {
        let error = with_context(|ctx| {
            let token = ctx.cancellation().clone();
            let resources = ResourceIndices::default();
            let mut builder = Builder::new(
                ctx,
                GltfCompression::None,
                RegisteredExtensions::default(),
                &resources,
            );
            let vertices = CHECK_ROWS + 1;
            let delta = MorphDelta::Dense(vec![[1.0, 0.0, 0.0]; vertices]);

            let error = write_morph(
                &mut builder,
                &delta,
                vertices,
                MorphMode::Absolute,
                |index| {
                    assert!(
                        index < CHECK_ROWS,
                        "conversion continued past the cancelled chunk"
                    );
                    if index == 0 {
                        token.cancel();
                    }
                    [0.0; 3]
                },
                true,
            )
            .unwrap_err();
            assert!(builder.bin.is_empty());
            Err(error)
        })
        .unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    }
}
