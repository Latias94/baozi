//! Source-bound measurement and checked writes inside retained-storage admission.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AnimationAuthoringFailure, AnimationAuthoringLimit,
    AnimationAuthoringSemanticError, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationRateKind, AnimationSamplePart, AnimationTargetAuthoring, CanonicalAuthoringControl,
    Presence,
};
use crate::canonical_scene::store::typed_storage::GeometryStorage;
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals,
    capacity, finish,
};
use crate::canonical_scene::store::typed_storage::deformation::DeformationStorage;
use crate::entity::{EntityNameError, MAX_ENTITY_NAME_BYTES};
use crate::math::Quat;
use crate::{SCENE_VALIDATION_POLL_INTERVAL, SceneValidationLimits, SceneValidationWork};

use super::*;

#[cfg(test)]
mod tests;

const CLIPS: usize = 0;
const CHANNELS: usize = 1;
const TIMES: usize = 2;
const VALUES: usize = 3;
const IN_TANGENTS: usize = 4;
const OUT_TANGENTS: usize = 5;
const NAMES: usize = 6;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum AnimationStorageBuildError<E> {
    Storage(TypedStorageBuildError<E>),
    Semantic(AnimationAuthoringSemanticError),
}

impl<E> From<TypedStorageBuildError<E>> for AnimationStorageBuildError<E> {
    fn from(error: TypedStorageBuildError<E>) -> Self {
        Self::Storage(error)
    }
}

impl<E> From<AnimationAuthoringSemanticError> for AnimationStorageBuildError<E> {
    fn from(error: AnimationAuthoringSemanticError) -> Self {
        Self::Semantic(error)
    }
}

/// Borrows one immutable input until its single build. Only fixed numeric length facts
/// accompany it; no target catalog, semantic proof, allocation, or reservation is retained.
#[derive(Debug)]
pub(in crate::canonical_scene::store) struct AnimationConstruction<'input> {
    input: AnimationAuthoringBatch<'input>,
    lengths: [u64; 7],
    canonical_bytes: u64,
    construction_work: u64,
    semantic_cells: u64,
}

impl<'input> AnimationConstruction<'input> {
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: AnimationAuthoringBatch<'input>,
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, AnimationAuthoringFailure<C::Error>> {
        control.poll().map_err(AnimationAuthoringFailure::Control)?;
        let mut lengths = [0; 7];
        lengths[CLIPS] = u64::from(collection_count(input.clips().len(), "animation clips")?);
        lengths[CHANNELS] = u64::from(collection_count(
            input.channels().len(),
            "animation channels",
        )?);
        // This lower bound also admits every descriptor visit before it occurs.
        check_limits(lengths, limits)?;
        let mut measured = 0_u64;
        for clip in input.clips() {
            let name_bytes = control
                .run_copy_unit(SceneValidationWork::Entity, || {
                    usize_count(
                        match clip.name() {
                            Presence::Absent => 0,
                            Presence::Present(name) => name.len(),
                        },
                        "animation name bytes",
                    )
                })
                .map_err(AnimationAuthoringFailure::Control)??;
            lengths[NAMES] = checked_add(lengths[NAMES], name_bytes, "animation name bytes")?;
            measured += 1;
            if measured.is_multiple_of(SCENE_VALIDATION_POLL_INTERVAL) {
                control.poll().map_err(AnimationAuthoringFailure::Control)?;
            }
        }
        for channel in input.channels() {
            let payloads = control
                .run_copy_unit(SceneValidationWork::Entity, || {
                    Ok::<_, AnimationAuthoringSemanticError>([
                        usize_count(channel.times().len(), "animation key times")?,
                        usize_count(channel.values().len(), "animation value scalars")?,
                        usize_count(
                            match channel.in_tangents() {
                                Presence::Absent => 0,
                                Presence::Present(values) => values.len(),
                            },
                            "animation in tangents",
                        )?,
                        usize_count(
                            match channel.out_tangents() {
                                Presence::Absent => 0,
                                Presence::Present(values) => values.len(),
                            },
                            "animation out tangents",
                        )?,
                    ])
                })
                .map_err(AnimationAuthoringFailure::Control)??;
            for (output, count) in lengths[TIMES..NAMES].iter_mut().zip(payloads) {
                *output = checked_add(*output, count, "animation scalar count")?;
            }
            measured += 1;
            if measured.is_multiple_of(SCENE_VALIDATION_POLL_INTERVAL) {
                control.poll().map_err(AnimationAuthoringFailure::Control)?;
            }
        }
        let (canonical_bytes, construction_work, semantic_cells) = check_limits(lengths, limits)?;
        animation_capacities(lengths).map_err(|_| overflow("typed animation capacity shape"))?;
        control.poll().map_err(AnimationAuthoringFailure::Control)?;
        Ok(Self {
            input,
            lengths,
            canonical_bytes,
            construction_work,
            semantic_cells,
        })
    }

    pub(in crate::canonical_scene::store) const fn clip_count(&self) -> u32 {
        self.lengths[CLIPS] as u32
    }

    pub(in crate::canonical_scene::store) const fn channel_count(&self) -> u32 {
        self.lengths[CHANNELS] as u32
    }

    pub(in crate::canonical_scene::store) const fn row_counts(&self) -> [u64; 2] {
        [self.lengths[CLIPS], self.lengths[CHANNELS]]
    }

    pub(in crate::canonical_scene::store) fn capacities(
        &self,
    ) -> Result<[CapacityPlan; 7], StorePlanError> {
        animation_capacities(self.lengths)
    }

    pub(in crate::canonical_scene::store) const fn name_bytes(&self) -> usize {
        self.lengths[NAMES] as usize
    }

    pub(in crate::canonical_scene::store) fn work(&self) -> Result<u64, StorePlanError> {
        animation_work(self.lengths)
    }

    pub(in crate::canonical_scene::store) const fn entity_count(&self) -> u64 {
        self.lengths[CLIPS] + self.lengths[CHANNELS]
    }

    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        self.lengths[CHANNELS] * 2
    }

    pub(in crate::canonical_scene::store) const fn reference_count(&self) -> u64 {
        self.edge_count()
    }

    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    pub(in crate::canonical_scene::store) const fn canonical_bytes(&self) -> u64 {
        self.canonical_bytes
    }

    pub(in crate::canonical_scene::store) const fn construction_work(&self) -> u64 {
        self.construction_work
    }

    pub(in crate::canonical_scene::store) const fn scratch_bytes(&self) -> u64 {
        0
    }

    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        self,
        canonical_index_by_local: &[u32],
        geometry: &GeometryStorage,
        deformation: &DeformationStorage,
        mut control: C,
    ) -> Result<(AnimationStorage, u64, u64), AnimationStorageBuildError<C::Error>> {
        let capacities = self
            .capacities()
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut storage = AnimationStorage {
            clips: allocate(capacities[CLIPS])?,
            channels: allocate(capacities[CHANNELS])?,
            times: allocate(capacities[TIMES])?,
            values: allocate(capacities[VALUES])?,
            in_tangents: allocate(capacities[IN_TANGENTS])?,
            out_tangents: allocate(capacities[OUT_TANGENTS])?,
            names: allocate(capacities[NAMES])?,
        };
        if self.input.clips().is_empty() && !self.input.channels().is_empty() {
            return Err(AnimationAuthoringSemanticError::UnownedChannels {
                unowned: self.input.channels().len(),
            }
            .into());
        }
        let mut previous_clip = None;
        let mut previous_channel = None;
        for (clip_index, clip) in self.input.clips().iter().copied().enumerate() {
            ensure_room(&storage.clips, capacities[CLIPS])?;
            let channel_start = storage.channels.len();
            let name_start = storage.names.len();
            let range = control
                .run_unit(|| {
                    validate_clip_header(clip_index, clip)?;
                    if let Some(previous) = previous_clip
                        && clip.source_index() <= previous
                    {
                        return Err(AnimationAuthoringSemanticError::ClipSourceIndexOrder {
                            clip: clip_index,
                            previous,
                            actual: clip.source_index(),
                        });
                    }
                    let authored = clip.channels();
                    if authored.offset() as usize != channel_start {
                        return Err(AnimationAuthoringSemanticError::ClipChannelRangeOrder {
                            clip: clip_index,
                            expected: channel_start as u32,
                            actual: authored.offset(),
                        });
                    }
                    let end = authored
                        .offset()
                        .checked_add(authored.count())
                        .map(|end| end as usize)
                        .filter(|&end| end <= self.input.channels().len())
                        .ok_or(
                            AnimationAuthoringSemanticError::ClipChannelRangeOutOfBounds {
                                clip: clip_index,
                                channel_count: self.input.channels().len(),
                            },
                        )?;
                    if clip_index + 1 == self.input.clips().len()
                        && end != self.input.channels().len()
                    {
                        return Err(AnimationAuthoringSemanticError::UnownedChannels {
                            unowned: self.input.channels().len() - end,
                        });
                    }
                    storage.clips.push(StoredAnimationClip {
                        source_index: clip.source_index(),
                        name: match clip.name() {
                            Presence::Absent => None,
                            Presence::Present(name) => {
                                Some(TextRange(TableRange::new(name_start, name.len())))
                            }
                        },
                        duration: clip.duration(),
                        time_domain: clip.time_domain(),
                        channels: TableRange::new(channel_start, end - channel_start),
                    });
                    Ok(channel_start..end)
                })
                .map_err(TypedStorageBuildError::Control)??;
            write_name(
                &mut storage.names,
                capacities[NAMES],
                clip_index,
                clip.name(),
                &mut control,
            )?;
            for (channel_index, input) in self.input.channels()[range].iter().copied().enumerate() {
                ensure_room(&storage.channels, capacities[CHANNELS])?;
                let times = TableRange::new(storage.times.len(), input.times().len());
                let values = TableRange::new(storage.values.len(), input.values().len());
                let in_tangents = match input.in_tangents() {
                    Presence::Absent => None,
                    Presence::Present(source) => {
                        Some(TableRange::new(storage.in_tangents.len(), source.len()))
                    }
                };
                let out_tangents = match input.out_tangents() {
                    Presence::Absent => None,
                    Presence::Present(source) => {
                        Some(TableRange::new(storage.out_tangents.len(), source.len()))
                    }
                };
                control
                    .run_unit(|| {
                        if let Some(previous) = previous_channel
                            && input.source_index() <= previous
                        {
                            return Err(AnimationAuthoringSemanticError::ChannelSourceIndexOrder {
                                channel: channel_index,
                                previous,
                                actual: input.source_index(),
                            });
                        }
                        validate_channel_header(clip_index, channel_index, input)?;
                        let target = stored_target(
                            clip_index,
                            channel_index,
                            input.target(),
                            canonical_index_by_local,
                        )?;
                        storage.channels.push(StoredAnimationChannel {
                            source_index: input.source_index(),
                            target,
                            interpolation: input.interpolation(),
                            pre_extrapolation: input.pre_extrapolation(),
                            post_extrapolation: input.post_extrapolation(),
                            times,
                            values,
                            in_tangents,
                            out_tangents,
                        });
                        Ok(())
                    })
                    .map_err(TypedStorageBuildError::Control)??;
                write_times(
                    &mut storage.times,
                    capacities[TIMES],
                    clip_index,
                    channel_index,
                    input.times(),
                    &mut control,
                )?;
                for (part, source, output, capacity) in [
                    (
                        AnimationSamplePart::Values,
                        Presence::Present(input.values()),
                        &mut storage.values,
                        capacities[VALUES],
                    ),
                    (
                        AnimationSamplePart::InTangents,
                        input.in_tangents(),
                        &mut storage.in_tangents,
                        capacities[IN_TANGENTS],
                    ),
                    (
                        AnimationSamplePart::OutTangents,
                        input.out_tangents(),
                        &mut storage.out_tangents,
                        capacities[OUT_TANGENTS],
                    ),
                ] {
                    if let Presence::Present(source) = source {
                        write_samples(
                            output,
                            capacity,
                            clip_index,
                            channel_index,
                            input,
                            part,
                            source,
                            geometry,
                            deformation,
                            &mut control,
                        )?;
                    }
                }
                previous_channel = Some(input.source_index());
            }
            previous_clip = Some(clip.source_index());
        }
        let (bytes, allocations) = backing_totals([
            finish(&storage.clips, capacities[CLIPS])?,
            finish(&storage.channels, capacities[CHANNELS])?,
            finish(&storage.times, capacities[TIMES])?,
            finish(&storage.values, capacities[VALUES])?,
            finish(&storage.in_tangents, capacities[IN_TANGENTS])?,
            finish(&storage.out_tangents, capacities[OUT_TANGENTS])?,
            finish(&storage.names, capacities[NAMES])?,
        ])?;
        Ok((storage, bytes, allocations))
    }
}

/// Seven actual lengths: clips, channels, times, values, in/out tangents, name bytes.
pub(in crate::canonical_scene::store) fn animation_capacities(
    lengths: [u64; 7],
) -> Result<[CapacityPlan; 7], StorePlanError> {
    u32::try_from(lengths[CLIPS]).map_err(|_| StorePlanError::SizeOverflow)?;
    u32::try_from(lengths[CHANNELS]).map_err(|_| StorePlanError::SizeOverflow)?;
    Ok([
        capacity::<StoredAnimationClip>(lengths[CLIPS])?,
        capacity::<StoredAnimationChannel>(lengths[CHANNELS])?,
        capacity::<f64>(lengths[TIMES])?,
        capacity::<f32>(lengths[VALUES])?,
        capacity::<f32>(lengths[IN_TANGENTS])?,
        capacity::<f32>(lengths[OUT_TANGENTS])?,
        capacity::<u8>(lengths[NAMES])?,
    ])
}

/// Each initialized row, scalar, and name byte is one real write action.
pub(in crate::canonical_scene::store) fn animation_work(
    lengths: [u64; 7],
) -> Result<u64, StorePlanError> {
    lengths.into_iter().try_fold(0_u64, |sum, count| {
        sum.checked_add(count).ok_or(StorePlanError::SizeOverflow)
    })
}

/// Initialized target-ABI header, rows, and pools; physical spare capacity is reconciled separately.
pub(in crate::canonical_scene::store) fn animation_canonical_bytes(
    lengths: [u64; 7],
) -> Result<u64, StorePlanError> {
    let widths = [
        std::mem::size_of::<StoredAnimationClip>(),
        std::mem::size_of::<StoredAnimationChannel>(),
        std::mem::size_of::<f64>(),
        std::mem::size_of::<f32>(),
        std::mem::size_of::<f32>(),
        std::mem::size_of::<f32>(),
        std::mem::size_of::<u8>(),
    ];
    let header = u64::try_from(std::mem::size_of::<AnimationStorage>())
        .map_err(|_| StorePlanError::SizeOverflow)?;
    lengths
        .into_iter()
        .zip(widths)
        .try_fold(header, |sum, (count, width)| {
            let width = u64::try_from(width).map_err(|_| StorePlanError::SizeOverflow)?;
            count
                .checked_mul(width)
                .and_then(|bytes| sum.checked_add(bytes))
                .ok_or(StorePlanError::SizeOverflow)
        })
}

fn check_limits(
    lengths: [u64; 7],
    limits: SceneValidationLimits,
) -> Result<(u64, u64, u64), AnimationAuthoringSemanticError> {
    let entities = checked_add(lengths[CLIPS], lengths[CHANNELS], "animation entities")?;
    let relations = lengths[CHANNELS]
        .checked_mul(2)
        .ok_or(overflow("animation relations"))?;
    let cells = lengths[TIMES..NAMES].iter().try_fold(0, |sum, &count| {
        checked_add(sum, count, "animation semantic cells")
    })?;
    let bytes = animation_canonical_bytes(lengths)
        .map_err(|_| overflow("typed animation initialized footprint"))?;
    let work = checked_add(
        animation_work(lengths).map_err(|_| overflow("animation writer work"))?,
        entities,
        "animation construction work",
    )?;
    for (limit, actual, maximum) in [
        (
            AnimationAuthoringLimit::Entities,
            entities,
            limits.max_entities(),
        ),
        (
            AnimationAuthoringLimit::Edges,
            relations,
            limits.max_edges(),
        ),
        (
            AnimationAuthoringLimit::References,
            relations,
            limits.max_references(),
        ),
        (
            AnimationAuthoringLimit::SemanticCells,
            cells,
            limits.max_payload_cells(),
        ),
        (
            AnimationAuthoringLimit::CanonicalBytes,
            bytes,
            limits.max_canonical_bytes(),
        ),
        (AnimationAuthoringLimit::Work, work, limits.max_work()),
    ] {
        if actual > maximum {
            return Err(AnimationAuthoringSemanticError::LimitExceeded {
                limit,
                actual,
                maximum,
            });
        }
    }
    Ok((bytes, work, cells))
}

fn validate_clip_header(
    clip: usize,
    input: AnimationClipAuthoring<'_>,
) -> Result<(), AnimationAuthoringSemanticError> {
    if let Presence::Present(name) = input.name()
        && name.len() > MAX_ENTITY_NAME_BYTES
    {
        return Err(AnimationAuthoringSemanticError::InvalidClipName {
            clip,
            source: EntityNameError::TooLong {
                actual: name.len(),
                maximum: MAX_ENTITY_NAME_BYTES,
            },
        });
    }
    if !input.duration().is_finite() || input.duration() < 0.0 {
        return Err(AnimationAuthoringSemanticError::InvalidDuration { clip });
    }
    let rate = match input.time_domain() {
        AnimationTimeDomain::Frames { rate } => Some((AnimationRateKind::Frames, rate)),
        AnimationTimeDomain::Ticks { rate: Some(rate) } => Some((AnimationRateKind::Ticks, rate)),
        AnimationTimeDomain::Seconds | AnimationTimeDomain::Ticks { rate: None } => None,
    };
    if let Some((kind, rate)) = rate
        && (!rate.is_finite() || rate <= 0.0)
    {
        return Err(AnimationAuthoringSemanticError::InvalidRate { clip, kind });
    }
    Ok(())
}

fn validate_channel_header(
    clip: usize,
    channel: usize,
    input: AnimationChannelAuthoring<'_>,
) -> Result<(), AnimationAuthoringSemanticError> {
    if input.times().is_empty() {
        return Err(AnimationAuthoringSemanticError::EmptyChannel { clip, channel });
    }
    for (part, payload) in [
        (AnimationSamplePart::InTangents, input.in_tangents()),
        (AnimationSamplePart::OutTangents, input.out_tangents()),
    ] {
        match (input.interpolation(), payload) {
            (AnimationInterpolation::CubicSpline, Presence::Absent) => {
                return Err(AnimationAuthoringSemanticError::MissingTangents {
                    clip,
                    channel,
                    part,
                });
            }
            (
                AnimationInterpolation::Step | AnimationInterpolation::Linear,
                Presence::Present(_),
            ) => {
                return Err(AnimationAuthoringSemanticError::UnexpectedTangents {
                    clip,
                    channel,
                    part,
                });
            }
            (AnimationInterpolation::CubicSpline, Presence::Present(source))
                if source.len() != input.values().len() =>
            {
                return Err(AnimationAuthoringSemanticError::TangentShape {
                    clip,
                    channel,
                    part,
                    expected: usize_count(input.values().len(), "animation tangent shape")?,
                    actual: source.len(),
                });
            }
            _ => {}
        }
    }
    Ok(())
}

fn stored_target(
    clip: usize,
    channel: usize,
    target: AnimationTargetAuthoring,
    canonical_index_by_local: &[u32],
) -> Result<StoredAnimationTarget, AnimationAuthoringSemanticError> {
    let node = match target {
        AnimationTargetAuthoring::NodeTranslation(node)
        | AnimationTargetAuthoring::NodeRotation(node)
        | AnimationTargetAuthoring::NodeScale(node) => node,
        AnimationTargetAuthoring::MeshInstanceMorphWeights(instance) => {
            return Ok(StoredAnimationTarget::MeshInstanceMorphWeights(
                StoredMeshInstanceIndex(instance),
            ));
        }
    };
    let canonical = canonical_index_by_local
        .get(node.index() as usize)
        .copied()
        .filter(|&canonical| canonical != 0 && canonical as usize <= canonical_index_by_local.len())
        .ok_or(AnimationAuthoringSemanticError::NodeTargetOutOfRange {
            clip,
            channel,
            node: node.index(),
            node_count: canonical_index_by_local.len(),
        })?;
    Ok(match target {
        AnimationTargetAuthoring::NodeTranslation(_) => {
            StoredAnimationTarget::NodeTranslation(StoredNodeIndex(canonical))
        }
        AnimationTargetAuthoring::NodeRotation(_) => {
            StoredAnimationTarget::NodeRotation(StoredNodeIndex(canonical))
        }
        AnimationTargetAuthoring::NodeScale(_) => {
            StoredAnimationTarget::NodeScale(StoredNodeIndex(canonical))
        }
        AnimationTargetAuthoring::MeshInstanceMorphWeights(_) => unreachable!(),
    })
}

fn write_name<C: TypedStorageBuildControl>(
    output: &mut Vec<u8>,
    plan: CapacityPlan,
    clip: usize,
    name: Presence<&str>,
    control: &mut C,
) -> Result<(), AnimationStorageBuildError<C::Error>> {
    let Presence::Present(name) = name else {
        return Ok(());
    };
    for (offset, character) in name.char_indices() {
        for (component, &byte) in name.as_bytes()[offset..offset + character.len_utf8()]
            .iter()
            .enumerate()
        {
            ensure_room(output, plan)?;
            control
                .run_string_unit(|| {
                    if component == 0 && character.is_control() {
                        return Err(AnimationAuthoringSemanticError::InvalidClipName {
                            clip,
                            source: EntityNameError::ControlCharacter { offset },
                        });
                    }
                    output.push(byte);
                    Ok(())
                })
                .map_err(TypedStorageBuildError::Control)??;
        }
    }
    Ok(())
}

fn write_times<C: TypedStorageBuildControl>(
    output: &mut Vec<f64>,
    plan: CapacityPlan,
    clip: usize,
    channel: usize,
    source: &[f64],
    control: &mut C,
) -> Result<(), AnimationStorageBuildError<C::Error>> {
    let mut previous = None;
    for (key, &time) in source.iter().enumerate() {
        ensure_room(output, plan)?;
        control
            .run_unit(|| {
                if !time.is_finite() {
                    return Err(AnimationAuthoringSemanticError::NonFiniteTime {
                        clip,
                        channel,
                        key,
                    });
                }
                if previous.is_some_and(|previous| previous >= time) {
                    return Err(
                        AnimationAuthoringSemanticError::TimesNotStrictlyIncreasing {
                            clip,
                            channel,
                            previous_key: key - 1,
                            key,
                        },
                    );
                }
                output.push(time);
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
        previous = Some(time);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_samples<C: TypedStorageBuildControl>(
    output: &mut Vec<f32>,
    plan: CapacityPlan,
    clip: usize,
    channel: usize,
    input: AnimationChannelAuthoring<'_>,
    part: AnimationSamplePart,
    source: &[f32],
    geometry: &GeometryStorage,
    deformation: &DeformationStorage,
    control: &mut C,
) -> Result<(), AnimationStorageBuildError<C::Error>> {
    let rotation = part == AnimationSamplePart::Values
        && matches!(input.target(), AnimationTargetAuthoring::NodeRotation(_));
    for (scalar, &value) in source.iter().enumerate() {
        ensure_room(output, plan)?;
        control
            .run_unit(|| -> Result<(), AnimationStorageBuildError<C::Error>> {
                if !value.is_finite() {
                    return Err(non_finite_sample(
                        clip,
                        channel,
                        input,
                        part,
                        scalar,
                        geometry,
                        deformation,
                    )?
                    .into());
                }
                if rotation && scalar % 4 == 3 {
                    let start = output
                        .len()
                        .checked_sub(3)
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    let components = output
                        .get(start..)
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    if !Quat::from_xyzw(components[0], components[1], components[2], value)
                        .is_unit()
                    {
                        return Err(AnimationAuthoringSemanticError::NonUnitQuaternion {
                            clip,
                            channel,
                            sample: scalar / 4,
                        }
                        .into());
                    }
                }
                output.push(value);
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    Ok(())
}

/// Actual target width is needed only to report a failed scalar's authored coordinates.
#[allow(clippy::too_many_arguments)]
fn non_finite_sample<E>(
    clip: usize,
    channel: usize,
    input: AnimationChannelAuthoring<'_>,
    part: AnimationSamplePart,
    scalar: usize,
    geometry: &GeometryStorage,
    deformation: &DeformationStorage,
) -> Result<AnimationAuthoringSemanticError, TypedStorageBuildError<E>> {
    let width = match input.target() {
        AnimationTargetAuthoring::NodeTranslation(_) | AnimationTargetAuthoring::NodeScale(_) => 3,
        AnimationTargetAuthoring::NodeRotation(_) => 4,
        AnimationTargetAuthoring::MeshInstanceMorphWeights(mesh_instance) => {
            let Some(instance) = geometry.mesh_instances.get(mesh_instance as usize) else {
                return Ok(
                    AnimationAuthoringSemanticError::MeshInstanceTargetOutOfRange {
                        clip,
                        channel,
                        mesh_instance,
                        mesh_instance_count: geometry.mesh_instances.len(),
                    },
                );
            };
            deformation
                .mesh_instances
                .get(mesh_instance as usize)
                .ok_or(TypedStorageBuildError::Invariant)?;
            geometry
                .logical_meshes
                .get(instance.logical_mesh.0 as usize)
                .ok_or(TypedStorageBuildError::Invariant)?;
            let logical = deformation
                .logical_morphs
                .get(instance.logical_mesh.0 as usize)
                .ok_or(TypedStorageBuildError::Invariant)?;
            let definitions = logical
                .definitions
                .get(&deformation.morph_definitions)
                .ok_or(TypedStorageBuildError::Invariant)?;
            if definitions.is_empty() {
                return Ok(AnimationAuthoringSemanticError::MorphTargetWidthZero {
                    clip,
                    channel,
                    mesh_instance,
                });
            }
            definitions.len()
        }
    };
    let expected = usize_count(input.times().len(), "animation sample shape").and_then(|keys| {
        keys.checked_mul(usize_count(width, "animation target width")?)
            .ok_or(overflow("animation sample shape"))
    });
    let expected = match expected {
        Ok(expected) => expected,
        Err(error) => return Ok(error),
    };
    if input.values().len() as u64 != expected {
        return Ok(AnimationAuthoringSemanticError::ValueShape {
            clip,
            channel,
            expected,
            actual: input.values().len(),
        });
    }
    Ok(AnimationAuthoringSemanticError::NonFiniteSample {
        clip,
        channel,
        part,
        sample: scalar / width,
        component: scalar % width,
    })
}

fn ensure_room<T, E>(output: &Vec<T>, plan: CapacityPlan) -> BuildResult<(), E> {
    if output.len() >= plan.desired_capacity() || output.len() == output.capacity() {
        return Err(TypedStorageBuildError::Invariant);
    }
    Ok(())
}

fn collection_count(
    count: usize,
    collection: &'static str,
) -> Result<u32, AnimationAuthoringSemanticError> {
    u32::try_from(count)
        .map_err(|_| AnimationAuthoringSemanticError::CountDomainTooLarge { collection })
}

fn usize_count(
    count: usize,
    dimension: &'static str,
) -> Result<u64, AnimationAuthoringSemanticError> {
    u64::try_from(count).map_err(|_| overflow(dimension))
}

fn checked_add(
    left: u64,
    right: u64,
    dimension: &'static str,
) -> Result<u64, AnimationAuthoringSemanticError> {
    left.checked_add(right).ok_or(overflow(dimension))
}

const fn overflow(dimension: &'static str) -> AnimationAuthoringSemanticError {
    AnimationAuthoringSemanticError::AccountingOverflow { dimension }
}
