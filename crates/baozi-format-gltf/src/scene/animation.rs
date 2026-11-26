use std::collections::HashSet;
use std::mem::size_of;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationTarget, AnimationValues, AuthoredTransform, NodeId, Quat, Scene,
};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportLimits, ImportMode, try_reserve};
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{is_unit, quaternion_length};
use crate::accessor::{AccessorData, Component, Shape, read_f32};
use crate::integer;
use crate::resources::Resources;
use crate::schema::{Document, Extensions, item, metadata};

#[derive(Deserialize)]
pub(crate) struct RawAnimation {
    name: Option<String>,
    channels: Vec<RawChannel>,
    samplers: Vec<RawSampler>,
    extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

#[derive(Deserialize)]
struct RawChannel {
    #[serde(deserialize_with = "integer::deserialize")]
    sampler: usize,
    target: RawTarget,
}

#[derive(Deserialize)]
struct RawTarget {
    #[serde(default, deserialize_with = "integer::optional")]
    node: Option<usize>,
    path: String,
}

#[derive(Deserialize)]
struct RawSampler {
    #[serde(deserialize_with = "integer::deserialize")]
    input: usize,
    #[serde(deserialize_with = "integer::deserialize")]
    output: usize,
    interpolation: Option<String>,
}

pub(super) fn read_animations(
    doc: &Document,
    resources: &Resources<'_>,
    nodes: &[Option<NodeId>],
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut remaining = usize::try_from(ctx.limits().max_total_bytes).unwrap_or(usize::MAX);
    for (index, raw) in doc.animations.iter().enumerate() {
        ctx.check_cancelled()?;
        let mut retained = 0;
        let mut omitted = 0;
        for channel in &raw.channels {
            ctx.check_cancelled()?;
            if let Some(source) = channel.target.node {
                if item(nodes, source, "animation target node")?.is_some() {
                    retained += 1;
                } else {
                    omitted += 1;
                }
            }
        }
        if retained == 0 {
            continue;
        }
        if omitted > 0 {
            let message = format!(
                "animation {index} has {omitted} channel(s) targeting nodes outside the selected scene"
            );
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(message));
            }
            ctx.warn(Diagnostic::warning("gltf-animation-scope", message));
        }

        let mut clip = AnimationClip {
            name: raw.name.clone(),
            metadata: metadata(raw.extras.as_deref(), raw.extensions.as_ref())?,
            ..Default::default()
        };
        try_reserve(&mut clip.channels, retained, "glTF animation channels")?;
        let mut targets = HashSet::new();
        for channel in &raw.channels {
            ctx.check_cancelled()?;
            let Some(source) = channel.target.node else {
                continue;
            };
            let Some(node) = nodes[source] else {
                if let Some(end) = declared_end(doc, raw, channel) {
                    clip.duration = clip.duration.max(end);
                }
                continue;
            };
            if !targets.insert((node, channel.target.path.as_str())) {
                return Err(ImportError::invalid_data(format!(
                    "animation {index} targets the same node property twice"
                )));
            }
            let target = target(scene, node, &channel.target.path)?;
            let sampler = item(&raw.samplers, channel.sampler, "animation sampler")?;
            let channel =
                read_channel(doc, resources, sampler, target, scene, &mut remaining, ctx)?;
            clip.duration = clip
                .duration
                .max(*channel.timestamps.last().expect("nonempty animation input"));
            clip.channels.push(channel);
        }
        try_reserve(&mut scene.animations, 1, "glTF animations")?;
        scene.animations.push(clip);
    }
    Ok(())
}

fn declared_end(doc: &Document, animation: &RawAnimation, channel: &RawChannel) -> Option<f64> {
    let sampler = animation.samplers.get(channel.sampler)?;
    let input = doc.accessors.get(sampler.input)?;
    if input.encoding() != (Shape::Scalar, Component::F32, false) || input.count() == 0 {
        return None;
    }
    let end = input.scalar_max()?;
    (end.is_finite() && end >= 0.0).then_some(end)
}

fn target(scene: &Scene, node: NodeId, path: &str) -> Result<AnimationTarget, ImportError> {
    let target = match path {
        "translation" => AnimationTarget::NodeTranslation(node),
        "rotation" => AnimationTarget::NodeRotation(node),
        "scale" => AnimationTarget::NodeScale(node),
        "weights" => {
            let instance = scene[node].mesh_instances.first().copied().ok_or_else(|| {
                ImportError::invalid_data("animation weights target has no mesh instance")
            })?;
            return Ok(AnimationTarget::MeshInstanceMorphWeights(instance));
        }
        _ => {
            return Err(ImportError::invalid_data(format!(
                "unsupported animation target path {path}"
            )));
        }
    };
    if matches!(scene[node].transform, AuthoredTransform::Matrix(_)) {
        return Err(ImportError::invalid_data(
            "TRS animation targets a matrix-authored node",
        ));
    }
    Ok(target)
}

fn read_channel(
    doc: &Document,
    resources: &Resources<'_>,
    sampler: &RawSampler,
    target: AnimationTarget,
    scene: &Scene,
    remaining: &mut usize,
    ctx: &mut ImportContext<'_>,
) -> Result<AnimationChannel, ImportError> {
    let (interpolation, stride) = match sampler.interpolation.as_deref().unwrap_or("LINEAR") {
        "STEP" => (AnimationInterpolation::Step, 1),
        "LINEAR" => (AnimationInterpolation::Linear, 1),
        "CUBICSPLINE" => (AnimationInterpolation::CubicSpline, 3),
        mode => {
            return Err(ImportError::invalid_data(format!(
                "unsupported animation interpolation {mode}"
            )));
        }
    };
    let input = item(&doc.accessors, sampler.input, "animation input accessor")?;
    if input.encoding() != (Shape::Scalar, Component::F32, false)
        || input.count() < 1 + usize::from(stride == 3)
    {
        return Err(ImportError::invalid_data(
            "animation input must have enough SCALAR float timestamps for its interpolation",
        ));
    }
    charge(remaining, input.count(), size_of::<f64>())?;
    let times = read_f32::<1>(doc, resources, sampler.input, input.count(), ctx)?;
    if times[0][0] < 0.0 || times.windows(2).any(|pair| pair[0][0] >= pair[1][0]) {
        return Err(ImportError::invalid_data(
            "animation timestamps must be nonnegative and strictly increasing",
        ));
    }
    let samples = checked_product(times.len(), stride)?;
    let output = sampler.output;
    let values = match target {
        AnimationTarget::NodeRotation(_) => {
            let mut values =
                read_output::<4>(doc, resources, output, samples, Shape::Vec4, remaining, ctx)?;
            normalize_rotations(&mut values, stride, ctx)?;
            AnimationValues::Quat(values)
        }
        AnimationTarget::MeshInstanceMorphWeights(instance) => {
            let target_count = scene[scene[instance].mesh].morph_targets.len();
            if target_count == 0 {
                return Err(ImportError::invalid_data(
                    "animation weights target has no morph targets",
                ));
            }
            let cells = checked_product(samples, target_count)?;
            let values =
                read_output::<1>(doc, resources, output, cells, Shape::Scalar, remaining, ctx)?;
            AnimationValues::MorphWeights {
                target_count,
                values: values.into_flattened(),
            }
        }
        _ => AnimationValues::Vec3(read_output::<3>(
            doc,
            resources,
            output,
            samples,
            Shape::Vec3,
            remaining,
            ctx,
        )?),
    };
    let mut timestamps = Vec::new();
    try_reserve(&mut timestamps, times.len(), "glTF animation timestamps")?;
    timestamps.extend(times.into_iter().map(|[time]| f64::from(time)));
    Ok(AnimationChannel {
        target,
        interpolation,
        extrapolation: AnimationExtrapolation::Clamp,
        timestamps,
        values,
    })
}

fn read_output<const N: usize>(
    doc: &Document,
    resources: &Resources<'_>,
    index: usize,
    count: usize,
    shape: Shape,
    remaining: &mut usize,
    ctx: &mut ImportContext<'_>,
) -> Result<Vec<[f32; N]>, ImportError> {
    let output = item(&doc.accessors, index, "animation output accessor")?;
    let (actual_shape, component, normalized) = output.encoding();
    let compatible = match component {
        Component::F32 => !normalized,
        Component::I8 | Component::I16 | Component::U8 | Component::U16 => {
            shape != Shape::Vec3 && normalized
        }
        Component::U32 => false,
    };
    if actual_shape != shape || output.count() != count || !compatible {
        return Err(ImportError::invalid_data(format!(
            "animation output accessor {index} has incompatible format or count"
        )));
    }
    charge(remaining, count, size_of::<[f32; N]>())?;
    AccessorData::open(doc, resources, index, count, false, ctx)?.floats(ctx)
}

fn normalize_rotations(
    values: &mut [[f32; 4]],
    stride: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut repaired = false;
    // Only the middle value of each cubic triplet is a rotation.
    for value in values
        .iter_mut()
        .skip(usize::from(stride == 3))
        .step_by(stride)
    {
        let length = quaternion_length(*value);
        if !is_unit(length) {
            if !length.is_finite() || ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(
                    "animation rotation sample must be a finite unit quaternion",
                ));
            }
            *value = if length == 0.0 {
                Quat::IDENTITY.to_array()
            } else {
                value.map(|component| (f64::from(component) / length) as f32)
            };
            repaired = true;
        }
    }
    if repaired {
        ctx.warn(Diagnostic::warning(
            "gltf-animation-rotation",
            "normalized non-unit animation rotation samples",
        ));
    }
    Ok(())
}

fn checked_product(count: usize, width: usize) -> Result<usize, ImportError> {
    count
        .checked_mul(width)
        .ok_or_else(|| ImportError::invalid_data("animation sample size overflow"))
}

fn charge(remaining: &mut usize, count: usize, width: usize) -> Result<(), ImportError> {
    let bytes = checked_product(count, width)?;
    ImportLimits::check_count("glTF animation bytes", bytes, *remaining)?;
    *remaining -= bytes;
    Ok(())
}
