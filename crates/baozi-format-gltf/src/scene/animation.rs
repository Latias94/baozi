use std::collections::{HashMap, HashSet};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform, NodeId, Quat, Scene,
};
use baozi_import::{
    Diagnostic, ImportContext, ImportError, ImportMode, try_reserve, try_reserve_map,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{is_unit, quaternion_length};
use crate::accessor::{AccessorData, Component, Shape};
use crate::budget::DecodeBudget;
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
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
    mut projection: Option<&mut HashMap<usize, usize>>,
) -> Result<(), ImportError> {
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

        let mut clip = AnimationClip::new(0.0, Vec::new());
        clip.name = raw.name.clone();
        clip.metadata = metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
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
            let channel = read_channel(doc, resources, sampler, target, scene, budget, ctx)?;
            clip.duration = clip
                .duration
                .max(*channel.timestamps.last().expect("nonempty animation input"));
            clip.channels.push(channel);
        }
        try_reserve(&mut scene.animations, 1, "glTF animations")?;
        if let Some(projection) = projection.as_deref_mut() {
            try_reserve_map(projection, 1, "glTF animation IDs")?;
            projection.insert(index, scene.animations.len());
        }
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
    match scene[node].transform {
        AuthoredTransform::Trs { .. } => Ok(target),
        AuthoredTransform::Matrix(_) => Err(ImportError::invalid_data(
            "TRS animation targets a matrix-authored node",
        )),
        _ => Err(ImportError::invalid_data(
            "TRS animation targets a node with an unsupported authored transform",
        )),
    }
}

fn read_channel(
    doc: &Document,
    resources: &Resources<'_>,
    sampler: &RawSampler,
    target: AnimationTarget,
    scene: &Scene,
    budget: &DecodeBudget,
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
    budget.check_array::<f64>(input.count())?;
    let input_data = AccessorData::open(doc, resources, sampler.input, input.count(), false, ctx)?;
    let mut timestamps = budget.array(input.count(), "glTF animation timestamps")?;
    input_data.for_each(ctx, |_, row| {
        let time = row[0];
        if time < 0.0 || timestamps.last().is_some_and(|&previous| previous >= time) {
            return Err(ImportError::invalid_data(
                "animation timestamps must be nonnegative and strictly increasing",
            ));
        }
        timestamps.push(time);
        Ok(())
    })?;
    let samples = checked_product(timestamps.len(), stride)?;
    let output = sampler.output;
    let values = match target {
        AnimationTarget::NodeRotation(_) => {
            let (mut values, component) =
                read_output::<4>(doc, resources, output, samples, Shape::Vec4, budget, ctx)?;
            normalize_rotations(&mut values, stride, component, ctx)?;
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
            let (values, _) =
                read_output::<1>(doc, resources, output, cells, Shape::Scalar, budget, ctx)?;
            AnimationValues::MorphWeights {
                target_count,
                values: values.into_flattened(),
            }
        }
        AnimationTarget::NodeTranslation(_) | AnimationTarget::NodeScale(_) => {
            let (values, _) =
                read_output::<3>(doc, resources, output, samples, Shape::Vec3, budget, ctx)?;
            AnimationValues::Vec3(values)
        }
        _ => {
            return Err(ImportError::invalid_data(
                "unsupported glTF animation target",
            ));
        }
    };
    Ok(AnimationChannel::new(
        target,
        interpolation,
        timestamps,
        values,
    ))
}

fn read_output<const N: usize>(
    doc: &Document,
    resources: &Resources<'_>,
    index: usize,
    count: usize,
    shape: Shape,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(Vec<[f32; N]>, Component), ImportError> {
    let output = item(&doc.accessors, index, "animation output accessor")?;
    let (actual_shape, component, normalized) = output.encoding();
    let compatible = if component == Component::F32 {
        !normalized
    } else {
        shape != Shape::Vec3 && normalized && component.normalization_divisor().is_some()
    };
    if actual_shape != shape || output.count() != count || !compatible {
        return Err(ImportError::invalid_data(format!(
            "animation output accessor {index} has incompatible format or count"
        )));
    }
    budget.check_array::<[f32; N]>(count)?;
    let values =
        AccessorData::open(doc, resources, index, count, false, ctx)?.floats(ctx, budget)?;
    Ok((values, component))
}

fn normalize_rotations(
    values: &mut [[f32; 4]],
    stride: usize,
    component: Component,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let rounding_tolerance = component
        .normalization_divisor()
        .map(|divisor| divisor.recip() + f64::from(f32::EPSILON));
    let mut repaired = false;
    // Only the middle value of each cubic triplet is a rotation.
    for value in values
        .iter_mut()
        .skip(usize::from(stride == 3))
        .step_by(stride)
    {
        let length = quaternion_length(*value);
        if length == 1.0 || (rounding_tolerance.is_none() && is_unit(length)) {
            continue;
        }
        let expected_rounding =
            rounding_tolerance.is_some_and(|tolerance| (length - 1.0).abs() <= tolerance);
        if !length.is_finite() || (!expected_rounding && ctx.mode() == ImportMode::Strict) {
            return Err(ImportError::invalid_data(
                "animation rotation sample must be a finite unit quaternion",
            ));
        }
        *value = if length == 0.0 {
            Quat::IDENTITY.to_array()
        } else {
            value.map(|component| (f64::from(component) / length) as f32)
        };
        repaired |= !expected_rounding;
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
