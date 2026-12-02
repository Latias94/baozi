mod pointer;

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    mem::size_of,
};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform, GltfAnimationPointer, NodeId, Quat, Scene,
};
use baozi_import::util::alloc::{try_reserve, try_reserve_map, try_reserve_set};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode};
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{SceneProjection, is_unit, quaternion_length};
use crate::accessor::{AccessorData, Component, Shape};
use crate::budget::{DECODED_BYTES, DecodeBudget};
use crate::integer;
use crate::materials::Appearance;
use crate::resources::Resources;
use crate::schema::{Document, Extensions, item};

#[derive(Deserialize)]
pub(crate) struct RawAnimation {
    name: Option<String>,
    channels: Vec<RawChannel>,
    samplers: Vec<RawSampler>,
    pub(crate) extensions: Option<Extensions>,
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
    extensions: Option<Extensions>,
}

#[derive(Deserialize)]
struct RawSampler {
    #[serde(deserialize_with = "integer::deserialize")]
    input: usize,
    #[serde(deserialize_with = "integer::deserialize")]
    output: usize,
    interpolation: Option<String>,
}

#[derive(PartialEq, Eq, Hash)]
enum SourceTarget<'a> {
    Node(usize, &'a str),
    Pointer(Cow<'a, str>),
}

impl<'a> SourceTarget<'a> {
    fn from_pointer(path: Cow<'a, str>) -> Self {
        fn node_property(path: &str) -> Option<(usize, &'static str)> {
            let (index, property) = path.strip_prefix("/nodes/")?.split_once('/')?;
            if (index.len() > 1 && index.starts_with('0'))
                || !index.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let index = index.parse::<u32>().ok()? as usize;
            let property = match property {
                "translation" => "translation",
                "rotation" => "rotation",
                "scale" => "scale",
                "weights" => "weights",
                _ => return None,
            };
            Some((index, property))
        }
        match node_property(&path) {
            Some((index, property)) => Self::Node(index, property),
            None => Self::Pointer(path),
        }
    }
}

#[derive(Clone, Copy)]
enum ResolvedTarget<'a> {
    Node(NodeId, &'a str, bool),
    Pointer(GltfAnimationPointer),
}

enum Resolution<'a> {
    Retained(ResolvedTarget<'a>),
    OutsideScene,
    SkippedTexture,
}

pub(crate) fn read_animations(
    doc: &Document,
    resources: &Resources<'_>,
    graph: &mut SceneProjection,
    appearance: &Appearance,
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
    project_animations: bool,
) -> Result<(), ImportError> {
    let pointers = pointer::Projection::new(doc, appearance);
    let budget = resources.budget();
    let mut names_charge = ctx.reserve_bytes(DECODED_BYTES, 0)?;
    let mut name_uniqueness = HashMap::new();
    for raw in &doc.animations {
        ctx.check_cancelled()?;
        if let Some(name) = raw.name.as_deref().filter(|name| !name.is_empty()) {
            if let Some(unique) = name_uniqueness.get_mut(name) {
                *unique = false;
            } else {
                names_charge.reserve_more(DECODED_BYTES, size_of::<(&str, bool)>() as u64)?;
                try_reserve_map(&mut name_uniqueness, 1, "glTF animation names")?;
                name_uniqueness.insert(name, true);
            }
        }
    }
    for (index, raw) in doc.animations.iter().enumerate() {
        ctx.check_cancelled()?;
        let mut projected = HashMap::new();
        let mut targets = HashSet::new();
        let mut retained = 0;
        let mut omitted = 0;
        let mut duration = 0.0f64;
        for (channel_index, channel) in raw.channels.iter().enumerate() {
            ctx.check_cancelled()?;
            let target = &channel.target;
            let is_pointer = pointer::is_pointer(target);
            let source = if is_pointer {
                match pointer::read_path(target) {
                    Ok(path) => SourceTarget::from_pointer(path),
                    Err(reason) => {
                        pointers.report_loss(ctx, index, channel_index, &reason)?;
                        duration = duration.max(declared_end(doc, raw, channel).unwrap_or(0.0));
                        continue;
                    }
                }
            } else if let Some(source) = target.node {
                SourceTarget::Node(source, &target.path)
            } else {
                continue;
            };
            let resolution = match &source {
                SourceTarget::Node(source, path) => {
                    match *item(&graph.nodes, *source, "animation target node")? {
                        Some(node) => Ok(Resolution::Retained(ResolvedTarget::Node(
                            node, path, is_pointer,
                        ))),
                        None => Ok(Resolution::OutsideScene),
                    }
                }
                SourceTarget::Pointer(path) => pointers.resolve(path, graph, scene),
            };
            try_reserve_set(&mut targets, 1, "glTF animation target set")?;
            if !targets.insert(source) {
                return Err(ImportError::invalid_data(format!(
                    "animation {index} targets the same property twice"
                )));
            }
            match resolution {
                Ok(Resolution::Retained(target)) => {
                    if is_pointer {
                        budget.charge_arrays(&[(1, size_of::<(usize, ResolvedTarget<'_>)>())])?;
                        try_reserve_map(&mut projected, 1, "glTF pointer projection")?;
                        projected.insert(channel_index, target);
                    }
                    retained += 1;
                    continue;
                }
                Ok(Resolution::OutsideScene) => omitted += 1,
                Ok(Resolution::SkippedTexture) => {}
                Err(reason) => pointers.report_loss(ctx, index, channel_index, &reason)?,
            }
            duration = duration.max(declared_end(doc, raw, channel).unwrap_or(0.0));
        }
        drop(targets);
        if retained == 0 {
            continue;
        }
        if omitted > 0 {
            let message = format!(
                "animation {index} has {omitted} channel(s) targeting objects outside the selected scene"
            );
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(message));
            }
            ctx.warn(Diagnostic::warning("gltf-animation-scope", message));
        }

        let mut clip = AnimationClip::new(duration, Vec::new());
        clip.name = raw.name.clone();
        clip.source_index = crate::provenance::index(index)?;
        clip.metadata = doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
        if let Some(packet) = doc.xmp.resolve(raw.extensions.as_ref(), ctx)? {
            clip.metadata.insert(crate::xmp::NAME.into(), packet);
        }
        if let Some(name) = raw
            .name
            .as_deref()
            .filter(|name| name_uniqueness.get(name) == Some(&true))
        {
            budget.charge_arrays(&[(name.len(), 1)])?;
            clip.unique_source_name = Some(name.into());
        }
        try_reserve(&mut clip.channels, retained, "glTF animation channels")?;
        for (channel_index, channel) in raw.channels.iter().enumerate() {
            ctx.check_cancelled()?;
            let target = if let Some(&target) = projected.get(&channel_index) {
                target
            } else if pointer::is_pointer(&channel.target) {
                continue;
            } else if let Some(node) = channel.target.node.and_then(|source| graph.nodes[source]) {
                ResolvedTarget::Node(node, &channel.target.path, false)
            } else {
                continue;
            };
            let sampler = item(&raw.samplers, channel.sampler, "animation sampler")?;
            let channel = read_channel(doc, resources, sampler, target, scene, budget, ctx)?;
            clip.duration = clip
                .duration
                .max(*channel.timestamps.last().expect("nonempty animation input"));
            clip.channels.push(channel);
        }
        try_reserve(&mut scene.animations, 1, "glTF animations")?;
        if project_animations {
            try_reserve_map(&mut graph.animations, 1, "glTF animation IDs")?;
            graph.animations.insert(index, scene.animations.len());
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
    projection: ResolvedTarget<'_>,
    scene: &Scene,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<AnimationChannel, ImportError> {
    let (target, pointer_encoding) = match projection {
        ResolvedTarget::Node(node, path, pointer) => (target(scene, node, path)?, pointer),
        ResolvedTarget::Pointer(pointer) => (AnimationTarget::Pointer(pointer.to_string()), true),
    };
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
    if matches!(projection, ResolvedTarget::Pointer(pointer) if pointer.is_bool())
        && interpolation != AnimationInterpolation::Step
    {
        return Err(ImportError::invalid_data(
            "boolean animation pointers require STEP interpolation",
        ));
    }
    let input = item(&doc.accessors, sampler.input, "animation input accessor")?;
    if input.encoding() != (Shape::Scalar, Component::F32, false)
        || input.count() < 1 + usize::from(stride == 3)
    {
        return Err(ImportError::invalid_data(
            "animation input must have enough SCALAR float timestamps for its interpolation",
        ));
    }
    budget.check_array::<f64>(input.count())?;
    let input_data =
        AccessorData::open(&resources.buffers, sampler.input, input.count(), false, ctx)?;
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
    let values = match (projection, &target) {
        (ResolvedTarget::Pointer(pointer), _) => {
            pointer::read_values(doc, resources, output, samples, stride, pointer, ctx)?
        }
        (_, AnimationTarget::NodeRotation(_)) => {
            let (mut values, component) = read_output::<4>(
                doc,
                resources,
                output,
                samples,
                Shape::Vec4,
                pointer_encoding,
                ctx,
            )?;
            normalize_rotations(&mut values, stride, component, ctx)?;
            AnimationValues::Quat(values)
        }
        (_, AnimationTarget::MeshInstanceMorphWeights(instance)) => {
            let target_count = scene[scene[*instance].mesh].morph_targets.len();
            if target_count == 0 {
                return Err(ImportError::invalid_data(
                    "animation weights target has no morph targets",
                ));
            }
            let cells = checked_product(samples, target_count)?;
            let (values, _) = read_output::<1>(
                doc,
                resources,
                output,
                cells,
                Shape::Scalar,
                pointer_encoding,
                ctx,
            )?;
            AnimationValues::MorphWeights {
                target_count,
                values: values.into_flattened(),
            }
        }
        (_, AnimationTarget::NodeTranslation(_) | AnimationTarget::NodeScale(_)) => {
            let (values, _) = read_output::<3>(
                doc,
                resources,
                output,
                samples,
                Shape::Vec3,
                pointer_encoding,
                ctx,
            )?;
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
    pointer_encoding: bool,
    ctx: &mut ImportContext<'_>,
) -> Result<(Vec<[f32; N]>, Component), ImportError> {
    let output = item(&doc.accessors, index, "animation output accessor")?;
    let (actual_shape, component, normalized) = output.encoding();
    let compatible = if pointer_encoding {
        !normalized || component.normalization_divisor().is_some()
    } else if component == Component::F32 {
        !normalized
    } else {
        shape != Shape::Vec3 && normalized && component.normalization_divisor().is_some()
    };
    if actual_shape != shape || output.count() != count || !compatible {
        return Err(ImportError::invalid_data(format!(
            "animation output accessor {index} has incompatible format or count"
        )));
    }
    let budget = resources.budget();
    budget.check_array::<[f32; N]>(count)?;
    let values =
        AccessorData::open(&resources.buffers, index, count, false, ctx)?.floats(ctx, budget)?;
    Ok((
        values,
        if normalized {
            component
        } else {
            Component::F32
        },
    ))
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
