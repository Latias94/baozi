use baozi_core::{LogicalMesh, MorphDelta, MorphMode};

use crate::{ExportContext, ExportError};

use super::super::{
    animation::{check_row, reserve},
    layer::{Layer, Value},
    project::numbered_name,
};

pub(super) fn write(
    layer: &mut Layer,
    mesh_prim: usize,
    animation: usize,
    mesh: &LogicalMesh,
    sources: &[(usize, usize)],
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut tokens = Vec::new();
    let mut targets = Vec::new();
    reserve(&mut tokens, mesh.morph_targets.len())?;
    reserve(&mut targets, mesh.morph_targets.len())?;
    for (index, info) in mesh.morph_targets.iter().enumerate() {
        ctx.check_cancelled()?;
        if !info.metadata.is_empty() {
            ctx.warn_loss(
                "usd.morph_metadata",
                "morph target metadata has no mapping in the OpenUSD export profile",
            )?;
        }
        if mesh
            .primitives
            .iter()
            .any(|part| part.morph_deltas[index].tangents.is_some())
        {
            ctx.warn_loss(
                "usd.morph_tangents",
                "OpenUSD BlendShape cannot store tangent offsets",
            )?;
        }
        let normal_offsets = mesh
            .primitives
            .iter()
            .any(|part| part.morph_deltas[index].normals.is_some());
        let mut points = Vec::new();
        let mut offsets = Vec::new();
        let mut normals = Vec::new();
        let mut narrowed = false;
        for (source, &(part, vertex)) in sources.iter().enumerate() {
            check_row(source, ctx)?;
            let part = &mesh.primitives[part];
            let target = &part.morph_deltas[index];
            let base = |kind| {
                if kind {
                    part.normals
                        .as_ref()
                        .map_or([0.0; 3], |stream| stream.values[vertex].map(f64::from))
                } else {
                    part.positions.get_f64(vertex)
                }
            };
            let absolute = info.mode == MorphMode::Absolute;
            let offset = offset(
                target.positions.as_ref(),
                vertex,
                absolute.then(|| base(false)),
                &mut narrowed,
            );
            let normal = normal_offsets.then(|| {
                self::offset(
                    target.normals.as_ref(),
                    vertex,
                    (absolute && target.normals.is_some()).then(|| base(true)),
                    &mut narrowed,
                )
            });
            if offset == [0.0; 3] && normal.is_none_or(|normal| normal == [0.0; 3]) {
                continue;
            }
            points.push(i32::try_from(source).map_err(|_| {
                ExportError::invalid_data("OpenUSD blend shape point index exceeds i32")
            })?);
            offsets.push(offset);
            if let Some(normal) = normal {
                normals.push(normal);
            }
        }
        if narrowed {
            ctx.warn_loss(
                "usd.morph_precision",
                "absolute morph offsets exceed the precision of OpenUSD float vectors",
            )?;
        }
        if points.is_empty() {
            reserve(&mut offsets, sources.len())?;
            offsets.resize(sources.len(), [0.0; 3]);
            if normal_offsets {
                reserve(&mut normals, sources.len())?;
                normals.resize(sources.len(), [0.0; 3]);
            }
        }
        let sparse = !points.is_empty() && points.len() < sources.len();
        let name = numbered_name("Shape", index, info.name.as_deref());
        let target = layer.add_prim(Some(mesh_prim), name.clone(), "BlendShape");
        tokens.push(name);
        targets.push(layer.path(target));
        let prim = &mut layer.prims[target];
        prim.display_name(info.name.as_deref());
        if sparse {
            prim.uniform("pointIndices", "int[]", Value::Ints(points));
        }
        prim.uniform("offsets", "vector3f[]", Value::Vec3s(offsets));
        if normal_offsets {
            prim.uniform("normalOffsets", "vector3f[]", Value::Vec3s(normals));
        }
    }
    layer.prims[mesh_prim].uniform("skel:blendShapes", "token[]", Value::Tokens(tokens.clone()));
    layer.prims[mesh_prim].relationship("skel:blendShapeTargets", targets);
    layer.prims[animation].uniform("blendShapes", "token[]", Value::Tokens(tokens));
    Ok(())
}

fn offset(
    source: Option<&MorphDelta>,
    vertex: usize,
    base: Option<[f64; 3]>,
    narrowed: &mut bool,
) -> [f32; 3] {
    let Some(values) = source else {
        return [0.0; 3];
    };
    let value = match values {
        MorphDelta::Dense(values) => values.get(vertex),
        MorphDelta::Sparse { indices, values } => u32::try_from(vertex)
            .ok()
            .and_then(|index| indices.binary_search(&index).ok())
            .and_then(|row| values.get(row)),
        _ => None,
    };
    match (value, base) {
        (Some(value), None) => *value,
        (Some(value), Some(base)) => std::array::from_fn(|lane| {
            let delta = f64::from(value[lane]) - base[lane];
            let limit = f64::from(f32::MAX);
            let projected = delta.clamp(-limit, limit) as f32;
            *narrowed |= f64::from(projected) + base[lane] != f64::from(value[lane]);
            projected
        }),
        (None, _) => [0.0; 3],
    }
}
