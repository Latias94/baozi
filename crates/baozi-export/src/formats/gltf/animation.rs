use std::borrow::Cow;

use baozi_core::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, Quat, Scene,
};
use serde_json::{Value, json};

use super::{
    Builder, CHECK_ROWS, GltfExtensionTarget as Target, any_in_chunks, bounds,
    graph::{Graph, rotation_array},
    map_in_chunks,
};
use crate::{ExportContext, ExportError};

pub(super) fn write<'scene>(
    builder: &mut Builder<'scene, '_>,
    scene: &'scene Scene,
    graph: &Graph,
) -> Result<(), ExportError> {
    let mut animations = Vec::with_capacity(scene.animations.len());
    for clip in &scene.animations {
        builder.ctx.check_cancelled()?;
        let target = Target::Animation(animations.len());
        let mut animation = builder.host_object(
            Some(target),
            clip.name.as_deref(),
            &clip.metadata,
            "animation",
        )?;
        let mut channels = Vec::with_capacity(clip.channels.len());
        let mut samplers = Vec::with_capacity(clip.channels.len());
        let mut last_time = 0.0f64;
        for channel in &clip.channels {
            builder.ctx.check_cancelled()?;
            let (path, nodes) = match &channel.target {
                AnimationTarget::NodeTranslation(node) => {
                    ("translation", Cow::Owned(vec![node.index()]))
                }
                AnimationTarget::NodeRotation(node) => ("rotation", Cow::Owned(vec![node.index()])),
                AnimationTarget::NodeScale(node) => ("scale", Cow::Owned(vec![node.index()])),
                AnimationTarget::MeshInstanceMorphWeights(instance) => (
                    "weights",
                    Cow::Borrowed(graph.instance_nodes[instance.index()].as_slice()),
                ),
                AnimationTarget::Pointer(_)
                | AnimationTarget::NodeEulerRotation { .. }
                | AnimationTarget::SparseMorphWeight { .. } => {
                    builder.ctx.warn_loss("gltf.animation_target", "glTF 2.0 cannot store pointer, Euler rotation, or independent sparse morph tracks")?;
                    continue;
                }
                _ => {
                    builder.ctx.warn_loss(
                        "gltf.animation_target",
                        "glTF omits unsupported animation targets",
                    )?;
                    continue;
                }
            };
            if nodes.is_empty() {
                builder.ctx.warn_loss(
                    "gltf.animation_placement",
                    "omitted an animation channel with no exported mesh placement",
                )?;
                continue;
            }
            if let Some(sampler) = write_sampler(builder, channel)? {
                let index = samplers.len();
                samplers.push(sampler);
                channels.extend(
                    nodes.iter().map(
                        |node| json!({"sampler": index, "target": {"node": node, "path": path}}),
                    ),
                );
                last_time =
                    last_time.max(*channel.timestamps.last().expect("valid animation channel"));
            }
        }
        if channels.is_empty() {
            builder.ctx.warn_loss(
                "gltf.empty_animation",
                "glTF requires at least one supported channel per animation",
            )?;
            builder.omit_extension_host(target)?;
            continue;
        }
        if last_time != clip.duration {
            builder.ctx.warn_loss(
                "gltf.animation_duration",
                "glTF derives the clip duration from its last animation key",
            )?;
        }
        animation.insert("channels".into(), Value::Array(channels));
        animation.insert("samplers".into(), Value::Array(samplers));
        animations.push(Value::Object(animation));
    }
    builder.array("animations", animations);
    Ok(())
}

fn write_sampler(
    builder: &mut Builder<'_, '_>,
    channel: &AnimationChannel,
) -> Result<Option<Value>, ExportError> {
    let interpolation = match channel.interpolation {
        AnimationInterpolation::Step => "STEP",
        AnimationInterpolation::Linear | AnimationInterpolation::Slerp => "LINEAR",
        AnimationInterpolation::CubicSpline if channel.timestamps.len() >= 2 => "CUBICSPLINE",
        AnimationInterpolation::CubicSpline => {
            builder.ctx.warn_loss(
                "gltf.animation_cubic_count",
                "glTF cubic splines require two keys; exported the single sample as a step",
            )?;
            "STEP"
        }
        AnimationInterpolation::Bezier => {
            builder.ctx.warn_loss(
                "gltf.animation_bezier",
                "glTF does not directly support Bezier animation; exported linear samples",
            )?;
            "LINEAR"
        }
        _ => {
            builder.ctx.warn_loss(
                "gltf.animation_interpolation",
                "glTF omits channels with unsupported animation interpolation",
            )?;
            return Ok(None);
        }
    };
    if channel.extrapolation != AnimationExtrapolation::Clamp {
        builder.ctx.warn_loss(
            "gltf.animation_extrapolation",
            "glTF clamps animation outside the authored key interval",
        )?;
    }
    let mut times = Vec::with_capacity(channel.timestamps.len());
    let mut previous = f32::NEG_INFINITY;
    let mut rounded = false;
    for chunk in channel.timestamps.chunks(CHECK_ROWS) {
        builder.ctx.check_cancelled()?;
        for &source in chunk {
            let time = source as f32;
            if !time.is_finite() || time <= previous {
                builder.ctx.warn_loss(
                    "gltf.animation_time_range",
                    "omitted animation keys that exceed or collide in the glTF float timestamp range",
                )?;
                return Ok(None);
            }
            rounded |= f64::from(time) != source;
            times.push([time]);
            previous = time;
        }
    }
    if rounded {
        builder.ctx.warn_loss(
            "gltf.animation_time_precision",
            "glTF animation inputs store 32-bit timestamps",
        )?;
    }
    let source_cubic = matches!(
        channel.interpolation,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
    );
    let only_samples = source_cubic && interpolation != "CUBICSPLINE";
    let output = match &channel.values {
        AnimationValues::Vec3(rows) => {
            let values = samples(builder.ctx, rows, only_samples)?;
            builder.vector_rows(&values, "VEC3", None)?
        }
        AnimationValues::Quat(rows) => {
            let mut values = samples(builder.ctx, rows, only_samples)?;
            let cubic = interpolation == "CUBICSPLINE";
            let stride = if cubic { 3 } else { 1 };
            let sample_offset = usize::from(cubic);
            let chunk_size = stride * CHECK_ROWS;
            if any_in_chunks(builder.ctx, &values, chunk_size, |chunk| {
                chunk
                    .iter()
                    .skip(sample_offset)
                    .step_by(stride)
                    .any(|&value| !super::unit(value))
            })? {
                builder.ctx.warn_loss(
                    "gltf.animation_rotation",
                    "glTF animation expects unit quaternions; normalized rotation samples",
                )?;
                if let Cow::Borrowed(rows) = values {
                    let mut copy = Vec::with_capacity(rows.len());
                    for chunk in rows.chunks(chunk_size) {
                        builder.ctx.check_cancelled()?;
                        copy.extend_from_slice(chunk);
                    }
                    values = Cow::Owned(copy);
                }
                for chunk in values.to_mut().chunks_mut(chunk_size) {
                    builder.ctx.check_cancelled()?;
                    for value in chunk.iter_mut().skip(sample_offset).step_by(stride) {
                        *value = rotation_array(Quat::from(*value));
                    }
                }
            }
            builder.animation_rotation_rows(&values, cubic)?
        }
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => {
            let values = if only_samples {
                let mut samples = Vec::with_capacity(values.len() / 3);
                let keys_per_chunk = (CHECK_ROWS / target_count).max(1);
                for chunk in values.chunks(3 * target_count * keys_per_chunk) {
                    builder.ctx.check_cancelled()?;
                    for sample in chunk.chunks_exact(*target_count).skip(1).step_by(3) {
                        samples.extend_from_slice(sample);
                    }
                }
                Cow::Owned(samples)
            } else {
                Cow::Borrowed(values.as_slice())
            };
            builder.rows(&values, 1, "SCALAR", 5126, None, f32::to_le_bytes)?
        }
        _ => {
            builder.ctx.warn_loss(
                "gltf.animation_values",
                "glTF omits channels with unsupported animation sample layouts",
            )?;
            return Ok(None);
        }
    };
    let mut input = builder.f32_rows(&times, "SCALAR", None)?;
    bounds(builder.ctx, &mut input, &times, false)?;
    let input = builder.accessor(input);
    Ok(Some(
        json!({"input": input, "output": builder.accessor(output), "interpolation": interpolation}),
    ))
}

fn samples<'a, T: Copy>(
    ctx: &ExportContext<'_>,
    rows: &'a [T],
    only_samples: bool,
) -> Result<Cow<'a, [T]>, ExportError> {
    if only_samples {
        let selected = map_in_chunks(ctx, rows.iter().skip(1).step_by(3), CHECK_ROWS, |&row| row)?;
        Ok(Cow::Owned(selected))
    } else {
        Ok(Cow::Borrowed(rows))
    }
}
