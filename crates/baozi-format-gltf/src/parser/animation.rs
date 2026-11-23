use super::accessor::{declared_component_bounds, has_backing_data};
use super::{
    AccessorContract, AccessorOwner, BufferData, ContentError, GEOMETRY_POLL_INTERVAL,
    MeshInstanceStorage, Result, authoring_u32, enforce_usize_limit, gltf_parse_error, to_u64,
    try_vec_capacity, try_vec_filled, validate_accessor,
};
use crate::document::schema as json;
use baozi_import::ParseContext;
use baozi_import::authoring::{
    AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationCurveAuthoring, AnimationCurveKind, AnimationExtrapolation, AnimationInterpolation,
    AnimationTargetAuthoring, AnimationTimeDomain, AuthoringRange, NodeLocalId, Presence,
};
use baozi_import::{
    DiagnosticCode, ImportWorkClass, MeteredString, MeteredVec, SourceScopeEntityKind,
};

const fn target_slot(property: AnimationCurveKind) -> usize {
    match property {
        AnimationCurveKind::Translation => 0,
        AnimationCurveKind::Rotation => 1,
        AnimationCurveKind::Scale => 2,
        AnimationCurveKind::MorphWeights => 3,
    }
}

const fn accessor_width(property: AnimationCurveKind) -> usize {
    match property {
        AnimationCurveKind::Translation | AnimationCurveKind::Scale => 3,
        AnimationCurveKind::Rotation => 4,
        AnimationCurveKind::MorphWeights => 1,
    }
}

#[derive(Debug, Clone, Copy)]
struct AnimationClipContract<'document> {
    source_index: usize,
    name: Option<&'document str>,
    materialization_offset: usize,
    materialization_count: usize,
    retained_channel_count: usize,
}

#[derive(Debug, Clone)]
struct AnimationChannelContract<'document> {
    input: AnimationInputContract<'document>,
    output: crate::document::Accessor<'document>,
    source_node_index: usize,
    property: AnimationCurveKind,
    interpolation: AnimationInterpolation,
    output_count: usize,
    value_width: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct AnimationCurveSourceKey {
    input_accessor: usize,
    output_accessor: usize,
    interpolation: u8,
    kind: u8,
    value_width: usize,
}

impl AnimationChannelContract<'_> {
    fn curve_source_key(&self) -> AnimationCurveSourceKey {
        AnimationCurveSourceKey {
            input_accessor: self.input.accessor.index(),
            output_accessor: self.output.index(),
            interpolation: self.interpolation as u8,
            kind: self.property as u8,
            value_width: self.value_width,
        }
    }
}

#[derive(Debug, Clone)]
struct AnimationInputContract<'document> {
    accessor: crate::document::Accessor<'document>,
    animation_index: usize,
    channel_index: usize,
    key_count: usize,
    bounds: Option<[f32; 2]>,
}

impl AnimationInputContract<'_> {
    fn preflight_bounds(&mut self) -> Result<()> {
        let row = self.accessor.row();
        let bounds =
            declared_component_bounds(row, 1, None).map_err(|reason| self.bounds_error(reason))?;
        let (Some([minimum, ..]), Some([maximum, ..])) = (bounds.min, bounds.max) else {
            return Err(self.bounds_error("requires min and max bounds").into());
        };
        self.bounds = has_backing_data(row).then_some([minimum, maximum]);
        Ok(())
    }

    fn bounds_error(&self, reason: &'static str) -> super::GltfFailure {
        super::GltfFailure::invalid_accessor(
            Some(self.accessor.index()),
            format_args!(
                "input {reason} (animation {}, channel {})",
                self.animation_index, self.channel_index
            ),
        )
    }
}

#[derive(Debug, Clone)]
enum AnimationMaterializationContract<'document> {
    Retained(AnimationChannelContract<'document>),
    DurationOnly(AnimationInputContract<'document>),
}

pub(super) struct AnimationContracts<'scope, 'document> {
    clips: MeteredVec<'scope, AnimationClipContract<'document>>,
    materialization_channels: MeteredVec<'scope, AnimationMaterializationContract<'document>>,
    pub(super) selected_animations: MeteredVec<'scope, bool>,
    pub(super) source_channels: MeteredVec<'scope, SourceChannelDisposition>,
    retained_channel_count: usize,
    source_accessor_count: usize,
    logical_cells: usize,
    total_name_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceChannelDisposition {
    Retained,
    ScopeOmitted,
    CoreIgnored,
}

impl SourceChannelDisposition {
    pub(super) const fn is_retained(self) -> bool {
        matches!(self, Self::Retained)
    }
}

struct AnimationClipStorage<'scope> {
    source_index: usize,
    name: Option<MeteredString<'scope>>,
    duration: f64,
    channel_offset: usize,
    channel_count: usize,
}

struct AnimationCurveStorage<'scope> {
    time_track: u32,
    kind: AnimationCurveKind,
    interpolation: AnimationInterpolation,
    values: MeteredVec<'scope, f32>,
    in_tangents: MeteredVec<'scope, f32>,
    out_tangents: MeteredVec<'scope, f32>,
}

pub(super) struct AnimationStorage<'scope> {
    clips: MeteredVec<'scope, AnimationClipStorage<'scope>>,
    channels: MeteredVec<'scope, AnimationChannelAuthoring>,
    curves: MeteredVec<'scope, AnimationCurveStorage<'scope>>,
    time_tracks: MeteredVec<'scope, MeteredVec<'scope, f64>>,
}

#[derive(Clone, Copy)]
enum CachedAnimationInput {
    Unread,
    Duration(f64),
    Retained { time_track: u32, duration: f64 },
}

pub(super) fn preflight<'scope, 'document>(
    ctx: &mut ParseContext<'scope, '_>,
    gltf: &'document crate::document::Document<'_>,
    selected_nodes: &[bool],
) -> Result<AnimationContracts<'scope, 'document>> {
    ctx.poll()?;
    let value = preflight_inner(ctx, gltf, selected_nodes);
    {
        ctx.poll()?;
        value
    }
}

fn preflight_inner<'scope, 'document>(
    ctx: &mut ParseContext<'scope, '_>,
    gltf: &'document crate::document::Document<'_>,
    selected_nodes: &[bool],
) -> Result<AnimationContracts<'scope, 'document>> {
    let source_animations = &gltf.tables().animations;
    let mut source_channel_count = 0usize;
    for (index, animation) in source_animations.iter().enumerate() {
        super::poll_parser_loop(ctx, index)?;
        source_channel_count = source_channel_count
            .checked_add(animation.channels.len())
            .ok_or_else(|| ctx.allocation_failure("gltf-animation-channel-count"))?;
    }
    let (target_nodes, target_meshes) = if source_channel_count == 0 {
        (0, 0)
    } else {
        (selected_nodes.len(), gltf.tables().meshes.len())
    };
    let node_target_count = target_nodes
        .checked_mul(4)
        .ok_or_else(|| ctx.allocation_failure("gltf-animation-target-count"))?;
    let mut seen_targets = try_vec_filled(
        ctx,
        node_target_count,
        usize::MAX,
        "gltf-animation-seen-targets",
    )?;

    let mut morph_widths = try_vec_filled(ctx, target_meshes, None, "gltf-animation-morph-widths")?;
    let mut clips = try_vec_capacity(
        ctx,
        source_animations.len(),
        "gltf-animation-contract-clips",
    )?;
    let mut materialization_channels = try_vec_capacity(
        ctx,
        source_channel_count,
        "gltf-animation-materialization-channels",
    )?;
    let mut selected_animations =
        try_vec_capacity(ctx, source_animations.len(), "gltf-animation-selection")?;
    let mut source_channels = try_vec_capacity(
        ctx,
        source_channel_count,
        "gltf-animation-channel-selection",
    )?;
    let mut logical_cells = 0usize;
    let mut total_name_bytes = 0usize;
    let mut retained_channel_count = 0usize;
    let mut visited_channels = 0usize;

    for animation in gltf.animations() {
        let animation_index = animation.index();
        let source_animation = source_animations.get(animation_index).ok_or_else(|| {
            gltf_parse_error(format_args!(
                "glTF animation {animation_index} is out of range"
            ))
        })?;
        let materialization_offset = materialization_channels.len();
        let mut runtime_channel_count = 0usize;
        let mut animation_selected = false;
        let mut animation_retained_channel_count = 0usize;
        let mut animation_cells = 0usize;

        for (channel_index, runtime_channel) in animation.channels().enumerate() {
            let runtime_channel = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                runtime_channel
            };
            if visited_channels.is_multiple_of(GEOMETRY_POLL_INTERVAL) {
                ctx.poll()?;
            }
            visited_channels = visited_channels
                .checked_add(1)
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-channel-progress"))?;
            runtime_channel_count = runtime_channel_count
                .checked_add(1)
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-runtime-channel-count"))?;
            let source_channel = source_animation
                .channels
                .get(channel_index)
                .ok_or_else(|| {
                    gltf_parse_error(format_args!(
                        "glTF animation {animation_index} channel {channel_index} is out of range"
                    ))
                })?;
            let json::animation::Target::Core {
                node: Some(source_node),
                path,
            } = source_channel.target
            else {
                // A channel without a core node has no effect in a core player.
                source_channels.try_push_reserved(SourceChannelDisposition::CoreIgnored)?;
                continue;
            };
            let source_node_index = source_node.value();
            let Some(selected) = selected_nodes.get(source_node_index).copied() else {
                return Err(gltf_parse_error(format_args!(
                    "glTF animation {animation_index} channel {channel_index} targets missing node {source_node_index}"
                )));
            };
            let property = map_property(path);
            let sampler_index = source_channel.sampler.value();
            let sampler = source_animation
                .samplers
                .get(sampler_index)
                .ok_or_else(|| {
                    gltf_parse_error(
                        format_args!(
                            "glTF animation {animation_index} channel {channel_index} sampler reference is out of range"
                        ),
                    )
                })?;
            let owner = AccessorOwner::Animation {
                animation_index,
                channel_index,
            };
            let input_info = validate_accessor(
                ctx,
                gltf,
                sampler.input.value(),
                owner,
                "input",
                AccessorContract::tightly_packed(
                    &[json::accessor::ComponentType::F32],
                    &[json::accessor::Type::Scalar],
                ),
            )?;
            if input_info.count == 0 {
                return Err(gltf_parse_error(format_args!(
                    "glTF animation {animation_index} channel {channel_index} input accessor is empty"
                )));
            }
            let runtime_sampler = runtime_channel.sampler();
            let input = AnimationInputContract {
                accessor: runtime_sampler.input(),
                animation_index,
                channel_index,
                key_count: input_info.count,
                bounds: None,
            };
            if !selected {
                source_channels.try_push_reserved(SourceChannelDisposition::ScopeOmitted)?;
                animation_cells = animation_cells
                    .checked_add(input.key_count)
                    .ok_or_else(|| ctx.allocation_failure("gltf-animation-duration-cells"))?;
                materialization_channels
                    .try_push_reserved(AnimationMaterializationContract::DurationOnly(input))?;
                continue;
            }

            let seen_index = source_node_index
                .checked_mul(4)
                .and_then(|base| base.checked_add(target_slot(property)))
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-target-index"))?;
            let seen = seen_targets
                .as_mut_slice()
                .get_mut(seen_index)
                .ok_or_else(|| {
                    ContentError::from(super::GltfFailure::internal(
                        "animation target membership is incomplete",
                    ))
                })?;
            if *seen == animation_index {
                return Err(gltf_parse_error(format_args!(
                    "glTF animation {animation_index} has a duplicate animation target at channel {channel_index}"
                )));
            }
            *seen = animation_index;

            let value_width = if property == AnimationCurveKind::MorphWeights {
                let source_node = gltf.tables().nodes.get(source_node_index).ok_or_else(|| {
                    ContentError::from(super::GltfFailure::internal(
                        "validated animation node reference is missing",
                    ))
                })?;
                let mesh_index = source_node
                    .mesh
                    .ok_or_else(|| {
                        channel_error_at(
                            animation_index,
                            channel_index,
                            "morph weights target a meshless node",
                        )
                    })?
                    .value();
                let mesh = gltf.tables().meshes.get(mesh_index).ok_or_else(|| {
                    channel_error_at(
                        animation_index,
                        channel_index,
                        "targets morph weights on a missing mesh",
                    )
                })?;
                let cached = morph_widths
                    .as_mut_slice()
                    .get_mut(mesh_index)
                    .ok_or_else(|| {
                        ContentError::from(super::GltfFailure::internal(
                            "animation morph width cache is incomplete",
                        ))
                    })?;
                let width = match *cached {
                    Some(width) => width,
                    None => {
                        let width = super::morph::target_count(ctx, mesh_index, mesh)?;
                        *cached = Some(width);
                        width
                    }
                };
                if width == 0 {
                    return Err(channel_error_at(
                        animation_index,
                        channel_index,
                        "targets morph weights on a mesh without morph targets",
                    ));
                }
                width
            } else {
                accessor_width(property)
            };

            let interpolation = map_interpolation(sampler.interpolation);
            if interpolation == AnimationInterpolation::CubicSpline && input.key_count < 2 {
                return Err(gltf_parse_error(format_args!(
                    "glTF animation {animation_index} channel {channel_index} cubic spline requires at least two keys"
                )));
            }
            let output = validate_accessor(
                ctx,
                gltf,
                sampler.output.value(),
                owner,
                "output",
                output_contract(property),
            )?;
            let output_multiplier = if interpolation == AnimationInterpolation::CubicSpline {
                3
            } else {
                1
            };
            let expected_output_count = input
                .key_count
                .checked_mul(output_multiplier)
                .and_then(|count| {
                    count.checked_mul(if property == AnimationCurveKind::MorphWeights {
                        value_width
                    } else {
                        1
                    })
                })
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-output-count"))?;
            if output.count != expected_output_count {
                return Err(gltf_parse_error(format_args!(
                    "glTF animation {animation_index} channel {channel_index} output accessor count {} does not match expected {expected_output_count}",
                    output.count
                )));
            }
            let output_cells = output
                .count
                .checked_mul(accessor_width(property))
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-output-cells"))?;
            let cell_count = input
                .key_count
                .checked_add(output_cells)
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-channel-cells"))?;
            animation_cells = animation_cells
                .checked_add(cell_count)
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-total-cells"))?;
            materialization_channels.try_push_reserved(
                AnimationMaterializationContract::Retained(AnimationChannelContract {
                    input,
                    output: runtime_sampler.output(),
                    source_node_index,
                    property,
                    interpolation,
                    output_count: output.count,
                    value_width,
                }),
            )?;
            source_channels.try_push_reserved(SourceChannelDisposition::Retained)?;
            animation_selected = true;
            animation_retained_channel_count = animation_retained_channel_count
                .checked_add(1)
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-retained-channel-count"))?;
        }

        if runtime_channel_count != source_animation.channels.len() {
            return Err(gltf_parse_error(format_args!(
                "glTF animation {animation_index} produced {runtime_channel_count} channels, expected {}",
                source_animation.channels.len()
            )));
        }
        let materialization_count = materialization_channels
            .len()
            .checked_sub(materialization_offset)
            .ok_or_else(|| ctx.allocation_failure("gltf-animation-materialization-range"))?;
        if animation_selected {
            let name = animation.name();
            if let Some(name) = name {
                let name_bytes = name.len();
                let string_limit = ctx.limits().max_string_bytes;
                enforce_usize_limit(ctx, "max_string_bytes", name_bytes, string_limit)?;
                total_name_bytes = total_name_bytes
                    .checked_add(name_bytes)
                    .ok_or_else(|| ctx.allocation_failure("gltf-animation-name-bytes"))?;
            }
            logical_cells = logical_cells
                .checked_add(animation_cells)
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-total-cells"))?;
            retained_channel_count = retained_channel_count
                .checked_add(animation_retained_channel_count)
                .ok_or_else(|| ctx.allocation_failure("gltf-animation-retained-channel-count"))?;
            clips.try_push_reserved(AnimationClipContract {
                source_index: animation_index,
                name,
                materialization_offset,
                materialization_count,
                retained_channel_count: animation_retained_channel_count,
            })?;
            preflight_clip_inputs(
                ctx,
                &mut materialization_channels.as_mut_slice()[materialization_offset..],
            )?;
        } else {
            materialization_channels.truncate(materialization_offset);
        }
        selected_animations.try_push_reserved(animation_selected)?;
    }
    if visited_channels != source_channel_count {
        return Err(gltf_parse_error(format_args!(
            "glTF animation iterator produced {visited_channels} channels, expected {source_channel_count}"
        )));
    }
    Ok(AnimationContracts {
        clips,
        materialization_channels,
        selected_animations,
        source_channels,
        retained_channel_count,
        source_accessor_count: gltf.tables().accessors.len(),
        logical_cells,
        total_name_bytes,
    })
}

fn preflight_clip_inputs(
    ctx: &mut ParseContext<'_, '_>,
    channels: &mut [AnimationMaterializationContract<'_>],
) -> Result<()> {
    let mut object_path = ctx.string("gltf-animation-loss-object-path");
    ctx.reserve_string(&mut object_path, 48)?;
    let channel_count = channels.len();
    for (ordinal, channel) in channels.iter_mut().enumerate() {
        if ordinal.is_multiple_of(GEOMETRY_POLL_INTERVAL) {
            let count = (channel_count - ordinal).min(GEOMETRY_POLL_INTERVAL);
            ctx.charge(ImportWorkClass::WorkUnits, 3 * to_u64(count))?;
        }
        let (input, duration_only) = match channel {
            AnimationMaterializationContract::Retained(channel) => (&mut channel.input, false),
            AnimationMaterializationContract::DurationOnly(input) => (input, true),
        };
        input.preflight_bounds()?;
        if !duration_only {
            continue;
        }
        let AnimationInputContract {
            animation_index,
            channel_index,
            ..
        } = *input;
        object_path.truncate(0);
        ctx.write_fmt(
            &mut object_path,
            format_args!("/animations/{animation_index}/channels/{channel_index}"),
        )?;
        let code =
            DiagnosticCode::new("gltf.animation_channel_outside_scene_omitted").map_err(|_| {
                ContentError::from(super::GltfFailure::internal(
                    "static glTF animation-loss code is invalid",
                ))
            })?;
        ctx.record_source_semantic_loss(
            code,
            SourceScopeEntityKind::AnimationChannel,
            object_path.as_str(),
            |details| {
                details.unsigned("animation_index", to_u64(animation_index));
                details.unsigned("channel_index", to_u64(channel_index));
            },
            format_args!(
                "glTF animation {animation_index} channel {channel_index} targets a node outside the selected scene"
            ),
        )?;
    }
    Ok(())
}

fn map_property(property: json::animation::Property) -> AnimationCurveKind {
    match property {
        json::animation::Property::Translation => AnimationCurveKind::Translation,
        json::animation::Property::Rotation => AnimationCurveKind::Rotation,
        json::animation::Property::Scale => AnimationCurveKind::Scale,
        json::animation::Property::MorphTargetWeights => AnimationCurveKind::MorphWeights,
    }
}

fn map_interpolation(interpolation: json::animation::Interpolation) -> AnimationInterpolation {
    match interpolation {
        json::animation::Interpolation::Step => AnimationInterpolation::Step,
        json::animation::Interpolation::Linear => AnimationInterpolation::Linear,
        json::animation::Interpolation::CubicSpline => AnimationInterpolation::CubicSpline,
    }
}

fn output_contract(property: AnimationCurveKind) -> AccessorContract {
    match property {
        AnimationCurveKind::Translation | AnimationCurveKind::Scale => {
            AccessorContract::tightly_packed(
                &[json::accessor::ComponentType::F32],
                &[json::accessor::Type::Vec3],
            )
        }
        // The glTF animation output profile permits float32 or normalized signed/unsigned
        // 8-/16-bit components for rotation and morph weights; weights remain SCALAR.
        AnimationCurveKind::Rotation | AnimationCurveKind::MorphWeights => {
            AccessorContract::tightly_packed(
                &[
                    json::accessor::ComponentType::I8,
                    json::accessor::ComponentType::U8,
                    json::accessor::ComponentType::I16,
                    json::accessor::ComponentType::U16,
                    json::accessor::ComponentType::F32,
                ],
                if property == AnimationCurveKind::Rotation {
                    &[json::accessor::Type::Vec4]
                } else {
                    &[json::accessor::Type::Scalar]
                },
            )
            .require_normalized_integer()
        }
    }
}

fn curve_source_slots<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    contracts: &AnimationContracts<'_, '_>,
) -> Result<MeteredVec<'scope, (AnimationCurveSourceKey, Option<u32>)>> {
    let mut sources = ctx.vec_with_capacity(
        "gltf-animation-curve-sources",
        contracts.retained_channel_count,
    )?;
    for channel in contracts.materialization_channels.as_slice() {
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        if let AnimationMaterializationContract::Retained(channel) = channel {
            sources.try_push_reserved((channel.curve_source_key(), None))?;
        }
    }
    // Sort the keys separately so clips and channels still decode in source order.
    sources.try_sort_unstable_by(|(left, _), (right, _)| -> Result<_> {
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        Ok(left.cmp(right))
    })?;
    let distinct = sources.try_partition_dedup_by(|(left, _), (right, _)| -> Result<_> {
        ctx.charge(ImportWorkClass::WorkUnits, 1)?;
        Ok(left == right)
    })?;
    sources.truncate(distinct);
    Ok(sources)
}

pub(super) fn build_storage<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    buffers: &[Option<BufferData<'_>>],
    node_ids: &[Option<NodeLocalId>],
    mesh_instances: &[MeshInstanceStorage],
    contracts: &AnimationContracts<'_, '_>,
) -> Result<AnimationStorage<'scope>> {
    ctx.poll()?;
    if contracts.clips.is_empty() {
        return Ok(AnimationStorage::empty(ctx));
    }
    // Admit the logical cells of every retained binding and duration obligation before
    // reading keys. The decoder charges only the cells it actually visits in each batch.
    ctx.enforce_resource_limit(
        "max_animation_cells",
        to_u64(contracts.logical_cells),
        to_u64(ctx.limits().max_animation_cells),
    )?;
    ctx.enforce_resource_limit(
        "max_canonical_string_bytes",
        to_u64(contracts.total_name_bytes),
        to_u64(ctx.limits().max_canonical_string_bytes),
    )?;
    let storage = {
        let mut clips =
            try_vec_capacity(ctx, contracts.clips.len(), "gltf-animation-storage-clips")?;
        let mut channels = try_vec_capacity(
            ctx,
            contracts.retained_channel_count,
            "gltf-animation-storage-channels",
        )?;
        let mut curves = ctx.vec("gltf-animation-storage-curves");
        let mut time_tracks = ctx.vec("gltf-animation-storage-time-tracks");
        let mut inputs = try_vec_filled(
            ctx,
            contracts.source_accessor_count,
            CachedAnimationInput::Unread,
            "gltf-animation-input-cache",
        )?;
        let mut curve_sources = curve_source_slots(ctx, contracts)?;
        let lookup_work = u64::from(usize::BITS - curve_sources.len().leading_zeros()) + 1;
        let mut instance_ids = None;
        for clip in contracts.clips.as_slice() {
            ctx.poll()?;
            let materialization_channels = checked_contract_range(ctx, contracts, *clip)?;
            let channel_offset = channels.len();
            let mut duration = 0.0_f64;
            for (index, contract) in materialization_channels.iter().enumerate() {
                super::poll_parser_loop(ctx, index)?;
                let channel_duration = match contract {
                    AnimationMaterializationContract::Retained(contract) => {
                        if contract.property == AnimationCurveKind::MorphWeights
                            && instance_ids.is_none()
                        {
                            instance_ids =
                                Some(build_instance_ids(ctx, node_ids.len(), mesh_instances)?);
                        }
                        let target = channel_target(
                            node_ids,
                            instance_ids.as_ref().map_or(&[], MeteredVec::as_slice),
                            contract,
                        )?;
                        let input = &mut inputs.as_mut_slice()[contract.input.accessor.index()];
                        let (time_track, channel_duration) = retain_time_track(
                            ctx,
                            buffers,
                            &contract.input,
                            input,
                            &mut time_tracks,
                        )?;
                        ctx.charge(ImportWorkClass::WorkUnits, lookup_work)?;
                        let key = contract.curve_source_key();
                        let slot = curve_sources
                            .as_slice()
                            .binary_search_by_key(&key, |&(source, _)| source)
                            .map_err(|_| {
                                super::GltfFailure::internal(
                                    "validated animation curve source is missing",
                                )
                            })?;
                        let curve = &mut curve_sources.as_mut_slice()[slot].1;
                        let curve_index = if let Some(index) = *curve {
                            index
                        } else {
                            let data = read_curve(ctx, buffers, contract, time_track)?;
                            let index =
                                authoring_u32(ctx, curves.len(), "gltf-animation-curve-index")?;
                            ctx.push(&mut curves, data)?;
                            *curve = Some(index);
                            index
                        };
                        channels.try_push_reserved(AnimationChannelAuthoring::new(
                            authoring_u32(
                                ctx,
                                contract.input.channel_index,
                                "gltf-animation-source-channel-index",
                            )?,
                            target,
                            curve_index,
                            AnimationExtrapolation::Constant,
                            AnimationExtrapolation::Constant,
                        ))?;
                        channel_duration
                    }
                    AnimationMaterializationContract::DurationOnly(contract) => {
                        let input = &mut inputs.as_mut_slice()[contract.accessor.index()];
                        match *input {
                            CachedAnimationInput::Retained { duration, .. }
                            | CachedAnimationInput::Duration(duration) => duration,
                            CachedAnimationInput::Unread => {
                                let duration = read_times(ctx, buffers, contract, None)?;
                                *input = CachedAnimationInput::Duration(duration);
                                duration
                            }
                        }
                    }
                };
                duration = duration.max(channel_duration);
            }
            let name = clip
                .name
                .map(|name| -> Result<_> {
                    let mut owned = ctx.string("gltf-normalized-clip-name");
                    ctx.reserve_string(&mut owned, name.len())?;
                    let mut rest = name;
                    while !rest.is_empty() {
                        ctx.poll()?;
                        let mut end = rest.len().min(super::BYTE_POLL_INTERVAL);
                        while !rest.is_char_boundary(end) {
                            end -= 1;
                        }
                        let (chunk, tail) = rest.split_at(end);
                        {
                            ctx.charge_batch([(ImportWorkClass::WorkUnits, to_u64(chunk.len()))])?;
                            ctx.append(&mut owned, chunk)
                        }?;
                        rest = tail;
                    }
                    Ok(owned)
                })
                .transpose()?;
            clips.try_push_reserved(AnimationClipStorage {
                source_index: clip.source_index,
                name,
                duration,
                channel_offset,
                channel_count: clip.retained_channel_count,
            })?;
        }
        if channels.len() != contracts.retained_channel_count {
            return Err(ContentError::from(super::GltfFailure::internal(
                "animation storage did not materialize every admitted channel",
            )));
        }
        AnimationStorage {
            clips,
            channels,
            curves,
            time_tracks,
        }
    };
    Ok(storage)
}

fn build_instance_ids<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    node_count: usize,
    mesh_instances: &[MeshInstanceStorage],
) -> Result<MeteredVec<'scope, Option<u32>>> {
    let mut ids = try_vec_filled(ctx, node_count, None, "gltf-animation-mesh-instance-map")?;
    for (ordinal, instance) in mesh_instances.iter().enumerate() {
        ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
        let slot = ids
            .as_mut_slice()
            .get_mut(instance.source_node_index)
            .ok_or_else(|| {
                ContentError::from(super::GltfFailure::internal(
                    "animation mesh instance source node is out of range",
                ))
            })?;
        if slot.is_some() {
            return Err(ContentError::from(super::GltfFailure::internal(
                "animation mesh instance source node is duplicated",
            )));
        }
        *slot = Some(authoring_u32(
            ctx,
            ordinal,
            "gltf-animation-mesh-instance-index",
        )?);
    }
    Ok(ids)
}

fn checked_contract_range<'a>(
    ctx: &mut ParseContext<'_, '_>,
    contracts: &'a AnimationContracts<'_, '_>,
    clip: AnimationClipContract<'_>,
) -> Result<&'a [AnimationMaterializationContract<'a>]> {
    let end = clip
        .materialization_offset
        .checked_add(clip.materialization_count)
        .ok_or_else(|| ctx.allocation_failure("gltf-animation-contract-range"))?;
    contracts
        .materialization_channels
        .as_slice()
        .get(clip.materialization_offset..end)
        .ok_or_else(|| {
            ContentError::from(super::GltfFailure::internal(
                "animation clip channel range is invalid",
            ))
        })
}

fn retain_time_track<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    buffers: &[Option<BufferData<'_>>],
    contract: &AnimationInputContract<'_>,
    cached: &mut CachedAnimationInput,
    time_tracks: &mut MeteredVec<'scope, MeteredVec<'scope, f64>>,
) -> Result<(u32, f64)> {
    if let CachedAnimationInput::Retained {
        time_track,
        duration,
    } = *cached
    {
        return Ok((time_track, duration));
    }
    // A duration-only use validates its input in source order and remembers the last
    // time. Allocate the full track only if a retained binding actually needs it.
    let mut times = ctx.vec("gltf-animation-times");
    let duration = read_times(ctx, buffers, contract, Some(&mut times))?;
    let time_track = authoring_u32(ctx, time_tracks.len(), "gltf-animation-time-track-index")?;
    ctx.push(time_tracks, times)?;
    *cached = CachedAnimationInput::Retained {
        time_track,
        duration,
    };
    Ok((time_track, duration))
}

fn read_times<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    buffers: &[Option<BufferData<'_>>],
    contract: &AnimationInputContract<'_>,
    mut times: Option<&mut MeteredVec<'scope, f64>>,
) -> Result<f64> {
    let error = |reason| channel_error_at(contract.animation_index, contract.channel_index, reason);
    let mut input = super::accessor::bind(ctx, contract.accessor, buffers)?
        .scalars()
        .ok_or_else(|| error("input accessor could not be read"))?;
    if let Some(times) = times.as_deref_mut() {
        ctx.reserve(times, contract.key_count)?;
    }
    let mut first = 0.0;
    let mut previous = None;
    for key in 0..contract.key_count {
        if key.is_multiple_of(GEOMETRY_POLL_INTERVAL) {
            let count = (contract.key_count - key).min(GEOMETRY_POLL_INTERVAL);
            let cells = to_u64(count);
            ctx.charge_batch([
                (ImportWorkClass::WorkUnits, cells),
                (ImportWorkClass::AnimationCells, cells),
            ])?;
        }
        {
            let time = next_gltf_value("glTF animation input iteration", &mut input)?
                .ok_or_else(|| error("input accessor ended early"))?;
            validate_animation_time(
                contract.animation_index,
                contract.channel_index,
                time,
                previous,
            )?;
            if key == 0 {
                first = time;
            }
            previous = Some(time);
            if let Some(times) = times.as_deref_mut() {
                times.try_push_reserved(f64::from(time))?;
            }
        };
    }
    if next_gltf_value("glTF animation input iteration", &mut input)?.is_some() {
        return Err(error("input accessor produced too many values"));
    }
    let last = previous.unwrap_or(0.0);
    if contract
        .bounds
        .is_some_and(|bounds| bounds != [first, last])
    {
        return Err(contract
            .bounds_error("bounds do not match timestamps")
            .into());
    }
    Ok(f64::from(last))
}

fn channel_target(
    node_ids: &[Option<NodeLocalId>],
    instance_ids: &[Option<u32>],
    contract: &AnimationChannelContract<'_>,
) -> Result<AnimationTargetAuthoring> {
    let node = || {
        node_ids
            .get(contract.source_node_index)
            .copied()
            .flatten()
            .ok_or_else(|| {
                ContentError::from(super::GltfFailure::internal(
                    "selected animation target has no canonical node identity",
                ))
            })
    };
    Ok(match contract.property {
        AnimationCurveKind::Translation => AnimationTargetAuthoring::NodeTranslation(node()?),
        AnimationCurveKind::Rotation => AnimationTargetAuthoring::NodeRotation(node()?),
        AnimationCurveKind::Scale => AnimationTargetAuthoring::NodeScale(node()?),
        AnimationCurveKind::MorphWeights => {
            let instance = instance_ids
                .get(contract.source_node_index)
                .copied()
                .flatten()
                .ok_or_else(|| {
                    ContentError::from(super::GltfFailure::internal(
                        "selected animation target has no canonical mesh instance identity",
                    ))
                })?;
            AnimationTargetAuthoring::MeshInstanceMorphWeights(instance)
        }
    })
}

fn read_curve<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    buffers: &[Option<BufferData<'_>>],
    contract: &AnimationChannelContract<'_>,
    time_track: u32,
) -> Result<AnimationCurveStorage<'scope>> {
    let scalar_count = contract
        .input
        .key_count
        .checked_mul(contract.value_width)
        .ok_or_else(|| ctx.allocation_failure("gltf-animation-value-count"))?;
    let mut values = try_vec_capacity(ctx, scalar_count, "gltf-animation-values")?;
    let tangent_count = if contract.interpolation == AnimationInterpolation::CubicSpline {
        scalar_count
    } else {
        0
    };
    let mut in_tangents = try_vec_capacity(ctx, tangent_count, "gltf-animation-in-tangents")?;
    let mut out_tangents = try_vec_capacity(ctx, tangent_count, "gltf-animation-out-tangents")?;

    let output = super::accessor::bind(ctx, contract.output, buffers)?;
    match contract.property {
        AnimationCurveKind::Translation | AnimationCurveKind::Scale => {
            let output = output
                .vectors::<3>()
                .ok_or_else(|| channel_error(contract, "output accessor shape is invalid"))?;
            read_output_vectors(
                ctx,
                contract,
                output,
                &mut values,
                &mut in_tangents,
                &mut out_tangents,
            )?;
        }
        AnimationCurveKind::Rotation => {
            let output = output
                .vectors::<4>()
                .ok_or_else(|| channel_error(contract, "rotation accessor shape is invalid"))?;
            read_output_vectors(
                ctx,
                contract,
                output,
                &mut values,
                &mut in_tangents,
                &mut out_tangents,
            )?;
        }
        AnimationCurveKind::MorphWeights => {
            let output = output
                .scalars()
                .ok_or_else(|| channel_error(contract, "weight accessor shape is invalid"))?;
            read_output_weights(
                ctx,
                contract,
                output,
                &mut values,
                &mut in_tangents,
                &mut out_tangents,
            )?;
        }
    }
    if values.len() != scalar_count
        || in_tangents.len() != tangent_count
        || out_tangents.len() != tangent_count
    {
        return Err(ContentError::from(super::GltfFailure::internal(
            "animation payload lengths changed after materialization",
        )));
    }
    Ok(AnimationCurveStorage {
        time_track,
        kind: contract.property,
        interpolation: contract.interpolation,
        values,
        in_tangents,
        out_tangents,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CubicPart {
    InTangent,
    Value,
    OutTangent,
}

impl CubicPart {
    const fn at(interpolation: AnimationInterpolation, ordinal: usize) -> Self {
        if matches!(interpolation, AnimationInterpolation::CubicSpline) {
            match ordinal % 3 {
                0 => Self::InTangent,
                1 => Self::Value,
                _ => Self::OutTangent,
            }
        } else {
            Self::Value
        }
    }

    const fn non_finite_reason(self) -> &'static str {
        match self {
            Self::InTangent => "contains a non-finite animation in tangent",
            Self::Value => "contains a non-finite animation value",
            Self::OutTangent => "contains a non-finite animation out tangent",
        }
    }
}

fn read_output_weights(
    ctx: &mut ParseContext<'_, '_>,
    contract: &AnimationChannelContract<'_>,
    mut output: impl Iterator<Item = f32>,
    values: &mut MeteredVec<'_, f32>,
    in_tangents: &mut MeteredVec<'_, f32>,
    out_tangents: &mut MeteredVec<'_, f32>,
) -> Result<()> {
    for ordinal in 0..contract.output_count {
        if ordinal.is_multiple_of(GEOMETRY_POLL_INTERVAL) {
            let count = (contract.output_count - ordinal).min(GEOMETRY_POLL_INTERVAL);
            let cells = to_u64(count);
            ctx.charge_batch([
                (ImportWorkClass::WorkUnits, cells),
                (ImportWorkClass::AnimationCells, cells),
            ])?;
        }
        {
            let weight = next_gltf_value("glTF animation weight output iteration", &mut output)?
                .ok_or_else(|| channel_error(contract, "output accessor ended early"))?;
            // Each cubic part contains one whole weight vector, not one scalar.
            let part = CubicPart::at(contract.interpolation, ordinal / contract.value_width);
            if !weight.is_finite() {
                return Err(channel_error(contract, part.non_finite_reason()));
            }
            match part {
                CubicPart::InTangent => in_tangents.try_push_reserved(weight)?,
                CubicPart::Value => values.try_push_reserved(weight)?,
                CubicPart::OutTangent => out_tangents.try_push_reserved(weight)?,
            }
        };
    }
    if next_gltf_value("glTF animation weight output iteration", &mut output)?.is_some() {
        return Err(channel_error(
            contract,
            "output accessor produced too many values",
        ));
    }
    Ok(())
}

fn read_output_vectors<const N: usize>(
    ctx: &mut ParseContext<'_, '_>,
    contract: &AnimationChannelContract<'_>,
    mut output: impl Iterator<Item = [f32; N]>,
    values: &mut MeteredVec<'_, f32>,
    in_tangents: &mut MeteredVec<'_, f32>,
    out_tangents: &mut MeteredVec<'_, f32>,
) -> Result<()> {
    if N != contract.value_width {
        return Err(ContentError::from(super::GltfFailure::internal(
            "animation reader value width changed after preflight",
        )));
    }
    for ordinal in 0..contract.output_count {
        if ordinal.is_multiple_of(GEOMETRY_POLL_INTERVAL) {
            let count = (contract.output_count - ordinal).min(GEOMETRY_POLL_INTERVAL);
            let cells = to_u64(count) * to_u64(N);
            ctx.charge_batch([
                (ImportWorkClass::WorkUnits, cells),
                (ImportWorkClass::AnimationCells, cells),
            ])?;
        }
        {
            let sample = next_gltf_value("glTF animation output iteration", &mut output)?
                .ok_or_else(|| channel_error(contract, "output accessor ended early"))?;
            let part = CubicPart::at(contract.interpolation, ordinal);
            if sample.iter().any(|value| !value.is_finite()) {
                return Err(channel_error(contract, part.non_finite_reason()));
            }
            if part == CubicPart::Value && contract.property == AnimationCurveKind::Rotation {
                let rotation = [sample[0], sample[1], sample[2], sample[3]].map(f64::from);
                if !crate::document::rotation_is_unit(rotation) {
                    return Err(channel_error(
                        contract,
                        "contains a non-unit animation rotation value",
                    ));
                }
            }
            match part {
                CubicPart::InTangent => in_tangents.try_extend_from_slice_reserved(&sample)?,
                CubicPart::Value => values.try_extend_from_slice_reserved(&sample)?,
                CubicPart::OutTangent => out_tangents.try_extend_from_slice_reserved(&sample)?,
            }
        };
    }
    if next_gltf_value("glTF animation output iteration", &mut output)?.is_some() {
        return Err(channel_error(
            contract,
            "output accessor produced too many values",
        ));
    }
    Ok(())
}

fn next_gltf_value<T>(
    _operation: &'static str,
    values: &mut impl Iterator<Item = T>,
) -> Result<Option<T>> {
    Ok(values.next())
}

fn channel_error(contract: &AnimationChannelContract<'_>, reason: &'static str) -> ContentError {
    channel_error_at(
        contract.input.animation_index,
        contract.input.channel_index,
        reason,
    )
}

fn validate_animation_time(
    animation_index: usize,
    channel_index: usize,
    time: f32,
    previous: Option<f32>,
) -> Result<()> {
    if !time.is_finite() {
        return Err(channel_error_at(
            animation_index,
            channel_index,
            "contains a non-finite animation time",
        ));
    }
    if time < 0.0 {
        return Err(channel_error_at(
            animation_index,
            channel_index,
            "contains a negative animation time",
        ));
    }
    if previous.is_some_and(|previous| previous >= time) {
        return Err(channel_error_at(
            animation_index,
            channel_index,
            "animation times are not strictly increasing",
        ));
    }
    Ok(())
}

fn channel_error_at(
    animation_index: usize,
    channel_index: usize,
    reason: &'static str,
) -> ContentError {
    gltf_parse_error(format_args!(
        "glTF animation {animation_index} channel {channel_index} {reason}"
    ))
}

impl<'scope> AnimationStorage<'scope> {
    pub(super) fn empty(ctx: &mut ParseContext<'scope, '_>) -> Self {
        Self {
            clips: ctx.vec("gltf-empty-animation-clips"),
            channels: ctx.vec("gltf-empty-animation-channels"),
            curves: ctx.vec("gltf-empty-animation-curves"),
            time_tracks: ctx.vec("gltf-empty-animation-time-tracks"),
        }
    }

    pub(super) fn authoring_tables<'model>(
        &'model self,
        ctx: &mut ParseContext<'scope, '_>,
    ) -> Result<AnimationAuthoringTables<'scope, 'model>> {
        let mut clips = try_vec_capacity(ctx, self.clips.len(), "gltf-animation-authoring-clips")?;
        for (index, clip) in self.clips.as_slice().iter().enumerate() {
            super::poll_parser_loop(ctx, index)?;
            let authored_clip = AnimationClipAuthoring::new(
                authoring_u32(ctx, clip.source_index, "gltf-animation-source-clip-index")?,
                clip.duration,
                AnimationTimeDomain::Seconds,
                AuthoringRange::new(
                    authoring_u32(ctx, clip.channel_offset, "gltf-animation-channel-offset")?,
                    authoring_u32(ctx, clip.channel_count, "gltf-animation-channel-count")?,
                ),
            );
            clips.try_push_reserved(match clip.name.as_ref() {
                Some(name) => authored_clip.with_name(name.as_str()),
                None => authored_clip,
            })?;
        }
        let mut curves =
            try_vec_capacity(ctx, self.curves.len(), "gltf-animation-authoring-curves")?;
        for (index, curve) in self.curves.as_slice().iter().enumerate() {
            super::poll_parser_loop(ctx, index)?;
            let (in_tangents, out_tangents) =
                if curve.interpolation == AnimationInterpolation::CubicSpline {
                    (
                        Presence::Present(curve.in_tangents.as_slice()),
                        Presence::Present(curve.out_tangents.as_slice()),
                    )
                } else {
                    (Presence::Absent, Presence::Absent)
                };
            curves.try_push_reserved(AnimationCurveAuthoring::new(
                curve.time_track,
                curve.kind,
                curve.interpolation,
                curve.values.as_slice(),
                in_tangents,
                out_tangents,
            ))?;
        }
        let mut time_tracks = try_vec_capacity(
            ctx,
            self.time_tracks.len(),
            "gltf-animation-authoring-time-tracks",
        )?;
        for (index, track) in self.time_tracks.as_slice().iter().enumerate() {
            super::poll_parser_loop(ctx, index)?;
            time_tracks.try_push_reserved(track.as_slice())?;
        }
        Ok(AnimationAuthoringTables {
            clips,
            channels: self.channels.as_slice(),
            curves,
            time_tracks,
        })
    }
}

pub(super) struct AnimationAuthoringTables<'session, 'model> {
    clips: MeteredVec<'session, AnimationClipAuthoring<'model>>,
    channels: &'model [AnimationChannelAuthoring],
    curves: MeteredVec<'session, AnimationCurveAuthoring<'model>>,
    time_tracks: MeteredVec<'session, &'model [f64]>,
}

impl AnimationAuthoringTables<'_, '_> {
    pub(super) fn batch(&self) -> AnimationAuthoringBatch<'_> {
        AnimationAuthoringBatch::new(
            self.clips.as_slice(),
            self.channels,
            self.curves.as_slice(),
            self.time_tracks.as_slice(),
        )
    }
}
