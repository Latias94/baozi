//! Emits glTF animation channels and samplers for the projected scene graph.
//!
//! `KHR_animation_pointer` targets resolve against emitted hosts. Independent morph
//! tracks are combined into a dense `weights` channel over one timeline per placement.

mod morph;
mod pointer;
mod projection;

use projection::ClipProjection;
pub(super) use projection::omit_collision_only_tracks;

use std::borrow::Cow;

use baozi_core::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, MeshInstanceId, Quat, Scene, SceneSpace,
};
use serde_json::{Value, json};

use super::{
    Builder, CHECK_ROWS, GltfExtensionTarget as Target, UNIT_LENGTH_TOLERANCE, any_in_chunks,
    bounds,
    geometry::MaterialUses,
    graph::{Graph, rotation_array},
    map_in_chunks,
};
use baozi_export::{ExportContext, ExportError};

pub(super) const POINTER_EXTENSION: &str = "KHR_animation_pointer";

enum ChannelTarget<'a> {
    Node(usize, &'static str),
    Weights(&'a [usize]),
    Pointers(Vec<pointer::Target>),
}

pub(super) fn write<'scene>(
    builder: &mut Builder<'scene, '_>,
    scene: &'scene Scene,
    graph: &mut Graph,
    materials: &MaterialUses,
    source_space: SceneSpace,
    uv_animation_losses: &[(usize, usize)],
) -> Result<(), ExportError> {
    let mut pointer_projection = pointer::Projection::new(materials, source_space);
    let mut animations = Vec::with_capacity(scene.animations.len());
    for (clip_index, clip) in scene.animations.iter().enumerate() {
        builder.ctx.check_cancelled()?;
        let projection = if builder.resources.has_collision_only_instances {
            ClipProjection::select(&scene.mesh_instances, clip, builder.resources, builder.ctx)?
        } else {
            None
        };
        if projection.as_ref().is_some_and(|p| p.omits_all(clip)) {
            continue;
        }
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
        let morphs = morph::collect(clip, builder.ctx)?;
        for (channel_index, mut channel) in clip.channels.iter().enumerate() {
            builder.ctx.check_cancelled()?;
            if projection.as_ref().is_some_and(|p| p.omits(channel_index)) {
                continue;
            }
            let lowered;
            let mut collided = false;
            let target = match channel.target {
                AnimationTarget::NodeTranslation(node) => {
                    ChannelTarget::Node(node.index(), "translation")
                }
                AnimationTarget::NodeRotation(node) => {
                    ChannelTarget::Node(node.index(), "rotation")
                }
                AnimationTarget::NodeScale(node) => ChannelTarget::Node(node.index(), "scale"),
                AnimationTarget::NodeEulerRotation { node, .. } => {
                    let Some(rotation) = baozi_export::util::lower_euler_rotation(
                        channel,
                        builder.ctx,
                        "gltf.animation_euler",
                    )?
                    else {
                        builder.ctx.warn_loss(
                            "gltf.animation_target",
                            "glTF omits unsupported Euler rotation curves",
                        )?;
                        continue;
                    };
                    lowered = rotation;
                    channel = &lowered;
                    ChannelTarget::Node(node.index(), "rotation")
                }
                AnimationTarget::MeshInstanceMorphWeights(instance) => {
                    let Some(nodes) = weights_nodes(graph, instance, builder.ctx)? else {
                        continue;
                    };
                    ChannelTarget::Weights(nodes)
                }
                AnimationTarget::SparseMorphWeight { instance, .. } => {
                    // glTF targets the whole weights array. Synthesis samples active lanes
                    // together and fills untouched lanes with authored defaults.
                    let group = &morphs[&instance];
                    if !group.should_write(channel_index, builder.ctx)? {
                        continue;
                    }
                    let Some(nodes) = weights_nodes(graph, instance, builder.ctx)? else {
                        continue;
                    };
                    (lowered, collided) = group.synthesize(scene, instance, builder.ctx)?;
                    channel = &lowered;
                    ChannelTarget::Weights(nodes)
                }
                AnimationTarget::Pointer(ref path) => {
                    if uv_animation_losses
                        .binary_search(&(clip_index, channel_index))
                        .is_ok()
                    {
                        builder.ctx.warn_loss(
                            "gltf.animation_pointer",
                            format!("{path} requires animation value conversion into glTF space"),
                        )?;
                        continue;
                    }
                    // Pointer projection also targets material copies made for different UV sets.
                    let targets =
                        pointer_projection.prepare(builder, scene, graph, channel, path)?;
                    if targets.is_empty() {
                        continue;
                    }
                    ChannelTarget::Pointers(targets)
                }
                _ => {
                    builder.ctx.warn_loss(
                        "gltf.animation_target",
                        "glTF omits unsupported animation targets",
                    )?;
                    continue;
                }
            };
            if let Some(sampler) = write_sampler(builder, channel, collided)? {
                let index = samplers.len();
                samplers.push(sampler);
                // Channels produced by graph expansion share the source sampler and key data.
                match target {
                    ChannelTarget::Node(node, path) => channels.push(json!({"sampler": index, "target": {"node": node, "path": path}})),
                    ChannelTarget::Weights(nodes) => channels.extend(nodes.iter().map(|node| {
                        json!({"sampler": index, "target": {"node": node, "path": "weights"}})
                    })),
                    ChannelTarget::Pointers(targets) => {
                        for target in targets {
                            builder.ctx.check_cancelled()?;
                            let target = target.emit(builder, &mut graph.nodes);
                            channels.push(json!({"sampler": index, "target": target}));
                        }
                    }
                }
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
        let duration = projection.map_or(clip.duration, |p| p.duration);
        if last_time != duration {
            builder.ctx.warn_loss(
                "gltf.animation_duration",
                "glTF derives the clip duration from its last animation key",
            )?;
        }
        animation.insert("channels".into(), Value::Array(channels));
        animation.insert("samplers".into(), Value::Array(samplers));
        super::graph::baozi_extras::write_animation_markers(
            builder.ctx,
            &mut animation,
            &clip.markers,
        )?;
        builder.attach_xmp(
            &mut animation,
            &clip.metadata,
            &format!("animation {}", animations.len()),
        )?;
        animations.push(Value::Object(animation));
    }
    builder.array("animations", animations);
    Ok(())
}

fn weights_nodes<'a>(
    graph: &'a Graph,
    instance: MeshInstanceId,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<&'a [usize]>, ExportError> {
    let nodes = &graph.instance_nodes[instance.index()];
    if nodes.is_empty() {
        ctx.warn_loss(
            "gltf.animation_placement",
            "omitted an animation channel with no exported mesh placement",
        )?;
        return Ok(None);
    }
    Ok(Some(nodes))
}

fn write_sampler(
    builder: &mut Builder<'_, '_>,
    channel: &AnimationChannel,
    collided: bool,
) -> Result<Option<Value>, ExportError> {
    if channel.extrapolation != AnimationExtrapolation::Clamp {
        builder.ctx.warn_loss(
            "gltf.animation_extrapolation",
            "glTF clamps animation outside the authored key interval",
        )?;
    }
    let mut times = Vec::with_capacity(channel.timestamps.len());
    let mut previous = f32::NEG_INFINITY;
    let mut rounded = collided;
    for chunk in channel.timestamps.chunks(CHECK_ROWS) {
        builder.ctx.check_cancelled()?;
        for &source in chunk {
            let time = source as f32;
            // Distinct source times can collide after narrowing. glTF times must increase.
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
            if collided {
                "merged morph animation keys with the same 32-bit glTF timestamp"
            } else {
                "glTF animation inputs store 32-bit timestamps"
            },
        )?;
    }

    // Lower Bezier curves against the actual quantized f32 glTF timestamps so Hermite
    // derivatives reproduce the authored Bezier curve shape on every written interval.
    let lowered_bezier;
    let channel = if channel.interpolation == AnimationInterpolation::Bezier {
        let mut quantized = channel.clone();
        quantized.timestamps = times.iter().map(|&[t]| f64::from(t)).collect();
        match baozi_core::lower_bezier_to_cubic_spline(&quantized) {
            Ok(cubic) => {
                lowered_bezier = cubic;
                &lowered_bezier
            }
            Err(_) => channel,
        }
    } else {
        channel
    };
    let interpolation = match channel.interpolation {
        AnimationInterpolation::Step => "STEP",
        AnimationInterpolation::Linear | AnimationInterpolation::Slerp => "LINEAR",
        AnimationInterpolation::CubicSpline if channel.timestamps.len() >= 2 => "CUBICSPLINE",
        AnimationInterpolation::CubicSpline => {
            if channel.extrapolation != AnimationExtrapolation::Clamp {
                builder.ctx.warn_loss(
                    "gltf.animation_cubic_count",
                    "glTF cubic splines require two keys; exported the single sample as a step",
                )?;
            }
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
    let source_cubic = matches!(
        channel.interpolation,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
    );
    let only_samples = source_cubic && interpolation != "CUBICSPLINE";
    let output = match &channel.values {
        AnimationValues::Bool(rows) => {
            builder.rows(rows, 1, "SCALAR", 5121, None, |value| [u8::from(value)])?
        }
        AnimationValues::Scalar(rows) => {
            let values = samples(builder.ctx, rows, only_samples)?;
            builder.rows(&values, 1, "SCALAR", 5126, None, f32::to_le_bytes)?
        }
        AnimationValues::Vec2(rows) => {
            let values = samples(builder.ctx, rows, only_samples)?;
            builder.vector_rows(&values, "VEC2", None)?
        }
        AnimationValues::Vec3(rows) => {
            let values = samples(builder.ctx, rows, only_samples)?;
            builder.vector_rows(&values, "VEC3", None)?
        }
        AnimationValues::Vec4(rows) => {
            let values = samples(builder.ctx, rows, only_samples)?;
            builder.vector_rows(&values, "VEC4", None)?
        }
        AnimationValues::Quat(rows) => {
            let mut values = samples(builder.ctx, rows, only_samples)?;
            let cubic = interpolation == "CUBICSPLINE";
            let stride = if cubic { 3 } else { 1 };
            // In a cubic triplet, only the middle row is a rotation. The other rows are derivatives.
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
                        *value = rotation_array(Quat::from(*value), UNIT_LENGTH_TOLERANCE);
                    }
                }
            }
            builder.animation_rotation_rows(&values, cubic)?
        }
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => {
            // The weights accessor is SCALAR, with all target lanes contiguous in each row.
            // Dropping cubic tangents keeps the middle row of each triplet.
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
