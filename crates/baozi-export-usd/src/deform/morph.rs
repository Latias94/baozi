use baozi_core::{LogicalMesh, MeshInstanceId, MorphDelta, MorphMode};

use baozi_export::{ExportContext, ExportError};

use super::super::{
    animation::{Motion, check_row, reserve, timestamps},
    layer::{Layer, Value},
    project::numbered_name,
};
use super::surface_primitives;

pub(super) struct Binding<'a> {
    pub(super) instance: MeshInstanceId,
    pub(super) tokens: Vec<String>,
    pub(super) defaults: &'a [f32],
}

pub(super) fn write(
    layer: &mut Layer,
    mesh_prim: usize,
    mesh: &LogicalMesh,
    sources: &[(usize, usize)],
    instance_scope: Option<MeshInstanceId>,
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<String>, ExportError> {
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
        if surface_primitives(mesh).any(|part| part.morph_deltas[index].tangents.is_some()) {
            ctx.warn_loss(
                "usd.morph_tangents",
                "OpenUSD BlendShape cannot store tangent offsets",
            )?;
        }
        let normal_offsets =
            surface_primitives(mesh).any(|part| part.morph_deltas[index].normals.is_some());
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
        let token = match instance_scope {
            Some(instance) => format!("Inst{instance}_{name}"),
            None => name.clone(),
        };
        let target = layer.add_prim(Some(mesh_prim), name, "BlendShape");
        tokens.push(token);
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
    Ok(tokens)
}

pub(super) fn finish(
    layer: &mut Layer,
    animation: usize,
    bindings: Vec<Binding<'_>>,
    motion: &Motion<'_>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let times = timestamps(
        bindings
            .iter()
            .flat_map(|binding| motion.morph_timestamps(binding.instance)),
        ctx,
    )?;
    let width = bindings.iter().map(|binding| binding.tokens.len()).sum();
    let mut defaults = Vec::new();
    reserve(&mut defaults, width)?;
    for binding in &bindings {
        ctx.check_cancelled()?;
        defaults.extend_from_slice(binding.defaults);
    }
    let mut samples = Vec::new();
    reserve(&mut samples, times.len())?;
    for time in times {
        ctx.check_cancelled()?;
        let mut values = Vec::new();
        reserve(&mut values, width)?;
        values.extend_from_slice(&defaults);
        let mut remaining = values.as_mut_slice();
        for binding in &bindings {
            let (weights, rest) = remaining.split_at_mut(binding.defaults.len());
            motion.sample_morphs(binding.instance, time, weights, ctx)?;
            remaining = rest;
        }
        samples.push((time, Value::Floats(values)));
    }
    let mut tokens = Vec::new();
    reserve(&mut tokens, width)?;
    for binding in bindings {
        ctx.check_cancelled()?;
        tokens.extend(binding.tokens);
    }
    let prim = &mut layer.prims[animation];
    prim.uniform("blendShapes", "token[]", Value::Tokens(tokens));
    prim.sampled(
        "blendShapeWeights",
        "float[]",
        Value::Floats(defaults),
        samples,
    );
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
