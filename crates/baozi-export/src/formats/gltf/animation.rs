use std::borrow::Cow;

use baozi_core::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, Quat, Scene,
};
use serde_json::{Value, json};

use super::{
    Builder, GltfExtensionTarget as Target, bounds,
    graph::{Graph, rotation_array},
};
use crate::ExportError;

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
    let times: Vec<_> = channel
        .timestamps
        .iter()
        .map(|&time| [time as f32])
        .collect();
    if times.iter().any(|[time]| !time.is_finite())
        || times.windows(2).any(|pair| pair[0][0] >= pair[1][0])
    {
        builder.ctx.warn_loss(
            "gltf.animation_time_range",
            "omitted animation keys that exceed or collide in the glTF float timestamp range",
        )?;
        return Ok(None);
    }
    if times
        .iter()
        .zip(&channel.timestamps)
        .any(|(&[time], &source)| f64::from(time) != source)
    {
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
            builder.vector_rows(&samples(rows, only_samples), "VEC3", None)?
        }
        AnimationValues::Quat(rows) => {
            let mut values = samples(rows, only_samples);
            let cubic = interpolation == "CUBICSPLINE";
            let stride = if cubic { 3 } else { 1 };
            if values
                .iter()
                .skip(usize::from(cubic))
                .step_by(stride)
                .any(|&value| !super::unit(value))
            {
                builder.ctx.warn_loss(
                    "gltf.animation_rotation",
                    "glTF animation expects unit quaternions; normalized rotation samples",
                )?;
                for value in values
                    .to_mut()
                    .iter_mut()
                    .skip(usize::from(cubic))
                    .step_by(stride)
                {
                    *value = rotation_array(Quat::from(*value));
                }
            }
            builder.animation_rotation_rows(&values, cubic)?
        }
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => {
            let values = if only_samples {
                Cow::Owned(
                    values
                        .chunks_exact(*target_count)
                        .skip(1)
                        .step_by(3)
                        .flatten()
                        .copied()
                        .collect(),
                )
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
    bounds(&mut input, &times, false);
    let input = builder.accessor(input);
    Ok(Some(
        json!({"input": input, "output": builder.accessor(output), "interpolation": interpolation}),
    ))
}

fn samples<T: Copy>(rows: &[T], only_samples: bool) -> Cow<'_, [T]> {
    if only_samples {
        Cow::Owned(rows.iter().skip(1).step_by(3).copied().collect())
    } else {
        Cow::Borrowed(rows)
    }
}
