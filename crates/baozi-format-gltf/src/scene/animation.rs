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
use baozi_import::{Diagnostic, DiagnosticSubject, ImportContext, ImportError, ImportMode};
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{SceneProjection, is_unit, matrix_translation_trs, quaternion_length};
use crate::accessor::{AccessorData, Component, Shape};
use crate::budget::{DECODED_BYTES, DecodeBudget};
use crate::integer;
use crate::materials::Appearance;
use crate::resources::{DecodeContext, Resources};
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
    WeightElement(usize, u32),
    Pointer(Cow<'a, str>),
}

impl<'a> SourceTarget<'a> {
    fn read(target: &'a RawTarget) -> Result<Option<Self>, ImportError> {
        if pointer::is_pointer(target) {
            return pointer::read_path(target).map(|path| Some(Self::from_pointer(path)));
        }
        Ok(target.node.map(|node| Self::Node(node, &target.path)))
    }

    fn from_pointer(path: Cow<'a, str>) -> Self {
        if let Some(target) = Self::node_pointer(&path) {
            return target;
        }
        Self::Pointer(path)
    }

    fn node_pointer(path: &str) -> Option<Self> {
        let (index, property) = path.strip_prefix("/nodes/")?.split_once('/')?;
        let node = canonical_index(index)? as usize;
        let property = match property {
            "translation" => "translation",
            "rotation" => "rotation",
            "scale" => "scale",
            "weights" => "weights",
            _ => {
                let index = canonical_index(property.strip_prefix("weights/")?)?;
                return Some(Self::WeightElement(node, index));
            }
        };
        Some(Self::Node(node, property))
    }
}

fn canonical_index(index: &str) -> Option<u32> {
    if (index.len() > 1 && index.starts_with('0'))
        || !index.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    index.parse().ok()
}

fn validate_targets(
    animation: &RawAnimation,
    index: usize,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    // Check overlaps across the entire animation before resolving any pointer.
    let mut targets = HashSet::new();
    let mut nodes_with_weight_elements = HashSet::new();
    for channel in &animation.channels {
        ctx.check_cancelled()?;
        let Ok(Some(target)) = SourceTarget::read(&channel.target) else {
            continue;
        };
        let overlapping_node = match target {
            SourceTarget::Node(node, "weights") => {
                nodes_with_weight_elements.contains(&node).then_some(node)
            }
            SourceTarget::WeightElement(node, _) => {
                if !nodes_with_weight_elements.contains(&node) {
                    try_reserve_set(
                        &mut nodes_with_weight_elements,
                        1,
                        "glTF weight target nodes",
                    )?;
                    nodes_with_weight_elements.insert(node);
                }
                targets
                    .contains(&SourceTarget::Node(node, "weights"))
                    .then_some(node)
            }
            _ => None,
        };
        if let Some(node) = overlapping_node {
            return Err(ImportError::invalid_data(format!(
                "animation {index} has overlapping weights targets for the whole array and an element on node {node}"
            )));
        }
        try_reserve_set(&mut targets, 1, "glTF animation target set")?;
        if !targets.insert(target) {
            return Err(ImportError::invalid_data(format!(
                "animation {index} targets the same property twice"
            )));
        }
    }
    Ok(())
}

fn check_input_bounds(
    doc: &Document,
    animation: &RawAnimation,
    ctx: &mut impl DecodeContext,
) -> Result<(), ImportError> {
    for sampler in &animation.samplers {
        ctx.check_cancelled()?;
        if doc
            .accessors
            .get(sampler.input)
            .is_some_and(|input| !input.has_bounds())
        {
            let message = format!(
                "animation input accessor {} is missing min/max",
                sampler.input
            );
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(message));
            }
            ctx.warn(Diagnostic::warning("gltf-animation-input-bounds", message));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum ResolvedTarget<'a> {
    Node {
        node: NodeId,
        path: &'a str,
        pointer: bool,
        matrix_authored: bool,
    },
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
        validate_targets(raw, index, ctx)?;
        let clip_subject = DiagnosticSubject::Animation {
            clip: index,
            channel: None,
        };
        check_input_bounds(doc, raw, &mut ctx.for_subject(clip_subject))?;
        let mut projected = HashMap::new();
        let mut retained = 0;
        let mut omitted = 0;
        let mut duration = 0.0f64;
        for (channel_index, channel) in raw.channels.iter().enumerate() {
            ctx.check_cancelled()?;
            let is_pointer = pointer::is_pointer(&channel.target);
            let source = match SourceTarget::read(&channel.target) {
                Ok(Some(source)) => source,
                Ok(None) => continue,
                Err(reason) => {
                    pointers.report_loss(ctx, index, channel_index, &reason)?;
                    duration = duration.max(declared_end(doc, raw, channel).unwrap_or(0.0));
                    continue;
                }
            };
            let resolution = match source {
                SourceTarget::Node(source, path) => {
                    match *item(&graph.nodes, source, "animation target node")? {
                        Some(node) => Ok(Resolution::Retained(ResolvedTarget::Node {
                            node,
                            path,
                            pointer: is_pointer,
                            matrix_authored: doc.nodes[source].matrix.is_some(),
                        })),
                        None => Ok(Resolution::OutsideScene),
                    }
                }
                SourceTarget::WeightElement(node, element) => Err(ImportError::invalid_data(
                    format!("targets unsupported weight element /nodes/{node}/weights/{element}"),
                )),
                SourceTarget::Pointer(path) => pointers.resolve(&path, graph, scene),
            };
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
            ctx.warn(
                Diagnostic::warning("gltf-animation-scope", message).with_subject(clip_subject),
            );
        }

        let mut clip = AnimationClip::new(duration, Vec::new());
        clip.name = raw.name.clone();
        clip.source_index = crate::provenance::index(index)?;
        let ignore_baozi_extras = ctx
            .option::<crate::GltfOptions>()
            .is_some_and(|options| options.ignore_baozi_extras);
        let (extras_metadata, markers) = super::baozi_extras::read_animation(
            raw.extras.as_deref(),
            ignore_baozi_extras,
            budget,
            &mut ctx.for_subject(clip_subject),
        )?;
        clip.metadata = doc.metadata(None, raw.extensions.as_ref())?;
        if let Some(extras) = extras_metadata {
            clip.metadata.insert("extras".into(), extras);
        }
        clip.markers = markers;
        if let Some(packet) = doc
            .xmp
            .resolve(raw.extensions.as_ref(), &mut ctx.for_subject(clip_subject))?
        {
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
            } else {
                let Some(source) = channel.target.node else {
                    continue;
                };
                let Some(node) = graph.nodes[source] else {
                    continue;
                };
                ResolvedTarget::Node {
                    node,
                    path: &channel.target.path,
                    pointer: false,
                    matrix_authored: doc.nodes[source].matrix.is_some(),
                }
            };
            let sampler = item(&raw.samplers, channel.sampler, "animation sampler")?;
            let subject = DiagnosticSubject::Animation {
                clip: index,
                channel: Some(channel_index),
            };
            let channel = read_channel(
                doc,
                resources,
                sampler,
                target,
                scene,
                budget,
                &mut ctx.for_subject(subject),
            )?;
            clip.duration = clip
                .duration
                .max(*channel.timestamps.last().expect("nonempty animation input"));
            clip.channels.push(channel);
        }
        for marker in &clip.markers {
            let end = marker.time + marker.duration.unwrap_or(0.0);
            if end.is_finite() {
                clip.duration = clip.duration.max(end);
            }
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

fn target(
    scene: &mut Scene,
    node: NodeId,
    path: &str,
    pointer: bool,
    matrix_authored: bool,
) -> Result<AnimationTarget, ImportError> {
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
    let transform = &mut scene[node].transform;
    if matrix_authored {
        // Rotation and scale are undefined in the Object Model for a JSON matrix node.
        if !pointer || path != "translation" {
            return Err(ImportError::invalid_data(
                "TRS animation targets a matrix-authored node",
            ));
        }
        if let AuthoredTransform::Matrix(matrix) = *transform {
            *transform = matrix_translation_trs(matrix).ok_or_else(|| {
                ImportError::invalid_data("animation pointer translation requires a node matrix that can be decomposed to TRS without loss")
            })?;
        }
    }
    match *transform {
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
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &mut impl DecodeContext,
) -> Result<AnimationChannel, ImportError> {
    let (target, pointer_encoding) = match projection {
        ResolvedTarget::Node {
            node,
            path,
            pointer,
            matrix_authored,
        } => (
            target(scene, node, path, pointer, matrix_authored)?,
            pointer,
        ),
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
            let (data, component) = open_output::<4>(
                doc,
                resources,
                output,
                samples,
                Shape::Vec4,
                pointer_encoding,
                ctx,
            )?;
            AnimationValues::Quat(read_rotations(
                &data, budget, samples, stride, component, ctx,
            )?)
        }
        (_, AnimationTarget::MeshInstanceMorphWeights(instance)) => {
            let target_count = scene[scene[*instance].mesh].morph_targets.len();
            if target_count == 0 {
                return Err(ImportError::invalid_data(
                    "animation weights target has no morph targets",
                ));
            }
            let cells = checked_product(samples, target_count)?;
            let (data, _) = open_output::<1>(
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
                values: data.floats::<1>(ctx, budget)?.into_flattened(),
            }
        }
        (_, AnimationTarget::NodeTranslation(_) | AnimationTarget::NodeScale(_)) => {
            let (data, _) = open_output::<3>(
                doc,
                resources,
                output,
                samples,
                Shape::Vec3,
                pointer_encoding,
                ctx,
            )?;
            AnimationValues::Vec3(data.floats(ctx, budget)?)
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

fn open_output<'a, const N: usize>(
    doc: &Document,
    resources: &'a Resources<'_>,
    index: usize,
    count: usize,
    shape: Shape,
    pointer_encoding: bool,
    ctx: &mut impl DecodeContext,
) -> Result<(AccessorData<'a>, Component), ImportError> {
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
    resources.budget().check_array::<[f32; N]>(count)?;
    let data = AccessorData::open(&resources.buffers, index, count, false, ctx)?;
    Ok((
        data,
        if normalized {
            component
        } else {
            Component::F32
        },
    ))
}

fn read_rotations(
    data: &AccessorData<'_>,
    budget: &DecodeBudget,
    count: usize,
    stride: usize,
    component: Component,
    ctx: &mut impl DecodeContext,
) -> Result<Vec<[f32; 4]>, ImportError> {
    let strict = ctx.mode() == ImportMode::Strict;
    let normalized_tolerance = ctx
        .strict_tolerances()
        .animation_rotation_length
        .filter(|_| strict && component.normalization_divisor().is_some());
    let mut values = if let Some(tolerance) = normalized_tolerance {
        // Check normalized integer keys at the precision used by the Khronos validator.
        let key_offset = usize::from(stride == 3);
        let mut values = budget.array(count, "accessor values")?;
        data.for_each(ctx, |index, row| {
            if index % stride == key_offset {
                let length = row.iter().map(|value| value.powi(2)).sum::<f64>().sqrt();
                if length == 0.0 || (length - 1.0).abs() > tolerance {
                    return Err(non_unit_rotation());
                }
            }
            values.push(std::array::from_fn(|lane| row[lane] as f32));
            Ok(())
        })?;
        values
    } else {
        data.floats(ctx, budget)?
    };
    normalize_rotations(
        &mut values,
        stride,
        component,
        strict && normalized_tolerance.is_none(),
        ctx,
    )?;
    Ok(values)
}

fn non_unit_rotation() -> ImportError {
    ImportError::invalid_data("animation rotation sample must be a finite unit quaternion")
}

fn normalize_rotations(
    values: &mut [[f32; 4]],
    stride: usize,
    component: Component,
    validate_strict: bool,
    ctx: &mut impl DecodeContext,
) -> Result<(), ImportError> {
    let rounding_tolerance = component
        .normalization_divisor()
        .map(|divisor| divisor.recip() + f64::from(f32::EPSILON));
    let configured = ctx.strict_tolerances().animation_rotation_length;
    let mut repaired = false;
    // Only the middle value of each cubic triplet is a rotation.
    for value in values
        .iter_mut()
        .skip(usize::from(stride == 3))
        .step_by(stride)
    {
        let length = quaternion_length(*value);
        let error = (length - 1.0).abs();
        let preserve = length == 1.0 || (rounding_tolerance.is_none() && is_unit(length));
        let expected_rounding = rounding_tolerance.is_some_and(|tolerance| error <= tolerance);
        if !length.is_finite()
            || (validate_strict
                && (length == 0.0
                    || configured.map_or(!preserve && !expected_rounding, |tolerance| {
                        error > tolerance
                    })))
        {
            return Err(non_unit_rotation());
        }
        if preserve {
            continue;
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
