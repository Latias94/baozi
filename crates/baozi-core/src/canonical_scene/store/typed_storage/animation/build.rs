//! Source-bound measurement and checked writes inside retained-storage admission.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AnimationAuthoringFailure, AnimationAuthoringLimit,
    AnimationAuthoringSemanticError, AnimationClipAuthoring, AnimationCurveAuthoring,
    AnimationRateKind, AnimationSamplePart, AnimationTargetAuthoring, CanonicalAuthoringControl,
    Presence,
};
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_bytes,
    capacity, finish, push,
};
use crate::canonical_scene::store::typed_storage::deformation::DeformationStorage;
use crate::canonical_scene::store::typed_storage::{GeometryStorage, authoring_node_index};
use crate::entity::{EntityNameError, MAX_ENTITY_NAME_BYTES};
use crate::math::Quat;

use super::*;

#[cfg(test)]
mod tests;

const CLIPS: usize = 0;
const CHANNELS: usize = 1;
const CURVES: usize = 2;
const TIME_TRACKS: usize = 3;
const TIMES: usize = 4;
const VALUES: usize = 5;
const IN_TANGENTS: usize = 6;
const OUT_TANGENTS: usize = 7;
const NAMES: usize = 8;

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
    lengths: [u64; 9],
    semantic_cells: u64,
}

impl<'input> AnimationConstruction<'input> {
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: AnimationAuthoringBatch<'input>,
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, AnimationAuthoringFailure<C::Error>> {
        debug_assert!(!input.is_empty());
        control.poll().map_err(AnimationAuthoringFailure::Control)?;
        let mut lengths = [0; 9];
        lengths[CLIPS] = u64::from(collection_count(input.clips().len(), "animation clips")?);
        lengths[CHANNELS] = u64::from(collection_count(
            input.channels().len(),
            "animation channels",
        )?);
        lengths[CURVES] = u64::from(collection_count(input.curves().len(), "animation curves")?);
        lengths[TIME_TRACKS] = u64::from(collection_count(
            input.time_tracks().len(),
            "animation time tracks",
        )?);
        check_limits(lengths, limits)?;
        for clip in input.clips() {
            let name_bytes = control
                .run_copy_unit(|| {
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
        }
        for times in input.time_tracks() {
            lengths[TIMES] = control
                .run_copy_unit(|| {
                    checked_add(
                        lengths[TIMES],
                        usize_count(times.len(), "animation key times")?,
                        "animation key times",
                    )
                })
                .map_err(AnimationAuthoringFailure::Control)??;
        }
        for curve in input.curves() {
            let payloads = control
                .run_copy_unit(|| {
                    Ok::<_, AnimationAuthoringSemanticError>([
                        usize_count(curve.values().len(), "animation value scalars")?,
                        usize_count(
                            match curve.in_tangents() {
                                Presence::Absent => 0,
                                Presence::Present(values) => values.len(),
                            },
                            "animation in tangents",
                        )?,
                        usize_count(
                            match curve.out_tangents() {
                                Presence::Absent => 0,
                                Presence::Present(values) => values.len(),
                            },
                            "animation out tangents",
                        )?,
                    ])
                })
                .map_err(AnimationAuthoringFailure::Control)??;
            for (output, count) in lengths[VALUES..NAMES].iter_mut().zip(payloads) {
                *output = checked_add(*output, count, "animation scalar count")?;
            }
        }
        let semantic_cells = check_limits(lengths, limits)?;
        animation_capacities(lengths).map_err(|_| overflow("typed animation capacity shape"))?;
        control.poll().map_err(AnimationAuthoringFailure::Control)?;
        Ok(Self {
            input,
            lengths,
            semantic_cells,
        })
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) const fn row_counts(&self) -> [u64; 2] {
        [self.lengths[CLIPS], self.lengths[CHANNELS]]
    }

    pub(in crate::canonical_scene::store) fn capacities(
        &self,
    ) -> Result<[CapacityPlan; 9], StorePlanError> {
        animation_capacities(self.lengths)
    }

    pub(in crate::canonical_scene::store) const fn name_bytes(&self) -> usize {
        self.lengths[NAMES] as usize
    }

    pub(in crate::canonical_scene::store) const fn entity_count(&self) -> u64 {
        self.lengths[CLIPS] + self.lengths[CHANNELS]
    }

    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        self.lengths[CHANNELS] * 2
    }

    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        self,
        authored_node_count: usize,
        geometry: &GeometryStorage,
        deformation: &DeformationStorage,
        mut control: C,
    ) -> Result<(AnimationStorage, u64), AnimationStorageBuildError<C::Error>> {
        let capacities = self
            .capacities()
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut storage = AnimationStorage::allocate(capacities)?;
        if self.input.clips().is_empty() && !self.input.channels().is_empty() {
            return Err(AnimationAuthoringSemanticError::UnownedChannels {
                unowned: self.input.channels().len(),
            }
            .into());
        }
        let mut previous_clip = None;
        for (clip_index, clip) in self.input.clips().iter().copied().enumerate() {
            let mut previous_channel = None;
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
                let flat_channel = storage.channels.len() as u32;
                let new_curve = control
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
                        let curve = next_curve(
                            self.input,
                            &storage,
                            clip_index,
                            channel_index,
                            input.curve(),
                        )?;
                        let target = stored_target(
                            clip_index,
                            channel_index,
                            input.target(),
                            authored_node_count,
                        )?;
                        storage.channels.push(StoredAnimationChannel {
                            source_index: input.source_index(),
                            target,
                            curve: input.curve(),
                            pre_extrapolation: input.pre_extrapolation(),
                            post_extrapolation: input.post_extrapolation(),
                        });
                        Ok(curve.map(|(curve, times)| (curve, times, target)))
                    })
                    .map_err(TypedStorageBuildError::Control)??;
                previous_channel = Some(input.source_index());
                let Some((curve, times, target)) = new_curve else {
                    continue;
                };
                if curve.time_track() as usize == storage.time_tracks.len() {
                    let time_range = TableRange::new(storage.times.len(), times.len());
                    push(
                        &mut storage.time_tracks,
                        capacities[TIME_TRACKS],
                        time_range,
                        &mut control,
                    )?;
                    write_times(
                        &mut storage.times,
                        capacities[TIMES],
                        clip_index,
                        channel_index,
                        times,
                        &mut control,
                    )?;
                }
                let row = StoredAnimationCurve {
                    time_track: curve.time_track(),
                    first_channel: flat_channel,
                    kind: curve.kind(),
                    interpolation: curve.interpolation(),
                    values: TableRange::new(storage.values.len(), curve.values().len()),
                    in_tangents: sample_range(storage.in_tangents.len(), curve.in_tangents()),
                    out_tangents: sample_range(storage.out_tangents.len(), curve.out_tangents()),
                };
                push(&mut storage.curves, capacities[CURVES], row, &mut control)?;
                let site = CurveWriteSite {
                    clip: clip_index,
                    channel: channel_index,
                    target,
                    kind: curve.kind(),
                    key_count: times.len(),
                    value_count: curve.values().len(),
                };
                for (part, source, output, capacity) in [
                    (
                        AnimationSamplePart::Values,
                        Presence::Present(curve.values()),
                        &mut storage.values,
                        capacities[VALUES],
                    ),
                    (
                        AnimationSamplePart::InTangents,
                        curve.in_tangents(),
                        &mut storage.in_tangents,
                        capacities[IN_TANGENTS],
                    ),
                    (
                        AnimationSamplePart::OutTangents,
                        curve.out_tangents(),
                        &mut storage.out_tangents,
                        capacities[OUT_TANGENTS],
                    ),
                ] {
                    if let Presence::Present(source) = source {
                        write_samples(
                            output,
                            capacity,
                            site,
                            part,
                            source,
                            geometry,
                            deformation,
                            &mut control,
                        )?;
                    }
                }
            }
            previous_clip = Some(clip.source_index());
        }
        if storage.curves.len() != self.input.curves().len() {
            return Err(AnimationAuthoringSemanticError::UnownedCurves {
                unowned: self.input.curves().len() - storage.curves.len(),
            }
            .into());
        }
        if storage.time_tracks.len() != self.input.time_tracks().len() {
            return Err(AnimationAuthoringSemanticError::UnownedTimeTracks {
                unowned: self.input.time_tracks().len() - storage.time_tracks.len(),
            }
            .into());
        }
        let bytes = storage.backing_bytes(capacities)?;
        Ok((storage, bytes))
    }
}

/// Actual lengths in allocation order, with scalar pools independent of their binding counts.
fn animation_capacities(lengths: [u64; 9]) -> Result<[CapacityPlan; 9], StorePlanError> {
    for &rows in &lengths[..TIMES] {
        u32::try_from(rows).map_err(|_| StorePlanError::SizeOverflow)?;
    }
    Ok([
        capacity::<StoredAnimationClip>(lengths[CLIPS])?,
        capacity::<StoredAnimationChannel>(lengths[CHANNELS])?,
        capacity::<StoredAnimationCurve>(lengths[CURVES])?,
        capacity::<TableRange<f64>>(lengths[TIME_TRACKS])?,
        capacity::<f64>(lengths[TIMES])?,
        capacity::<f32>(lengths[VALUES])?,
        capacity::<f32>(lengths[IN_TANGENTS])?,
        capacity::<f32>(lengths[OUT_TANGENTS])?,
        capacity::<u8>(lengths[NAMES])?,
    ])
}

impl AnimationStorage {
    pub(in crate::canonical_scene::store) fn capacities(
        &self,
    ) -> Result<[CapacityPlan; 9], StorePlanError> {
        animation_capacities(
            [
                self.clips.len(),
                self.channels.len(),
                self.curves.len(),
                self.time_tracks.len(),
                self.times.len(),
                self.values.len(),
                self.in_tangents.len(),
                self.out_tangents.len(),
                self.names.len(),
            ]
            .map(|length| length as u64),
        )
    }

    pub(in crate::canonical_scene::store) fn allocate<E>(
        capacities: [CapacityPlan; 9],
    ) -> BuildResult<Self, E> {
        Ok(Self {
            clips: allocate(capacities[CLIPS])?,
            channels: allocate(capacities[CHANNELS])?,
            curves: allocate(capacities[CURVES])?,
            time_tracks: allocate(capacities[TIME_TRACKS])?,
            times: allocate(capacities[TIMES])?,
            values: allocate(capacities[VALUES])?,
            in_tangents: allocate(capacities[IN_TANGENTS])?,
            out_tangents: allocate(capacities[OUT_TANGENTS])?,
            names: allocate(capacities[NAMES])?,
        })
    }

    pub(in crate::canonical_scene::store) fn backing_bytes<E>(
        &self,
        capacities: [CapacityPlan; 9],
    ) -> BuildResult<u64, E> {
        backing_bytes([
            finish(&self.clips, capacities[CLIPS])?,
            finish(&self.channels, capacities[CHANNELS])?,
            finish(&self.curves, capacities[CURVES])?,
            finish(&self.time_tracks, capacities[TIME_TRACKS])?,
            finish(&self.times, capacities[TIMES])?,
            finish(&self.values, capacities[VALUES])?,
            finish(&self.in_tangents, capacities[IN_TANGENTS])?,
            finish(&self.out_tangents, capacities[OUT_TANGENTS])?,
            finish(&self.names, capacities[NAMES])?,
        ])
    }
}

fn sample_range(start: usize, samples: Presence<&[f32]>) -> Option<TableRange<f32>> {
    match samples {
        Presence::Absent => None,
        Presence::Present(samples) => Some(TableRange::new(start, samples.len())),
    }
}

fn check_limits(
    lengths: [u64; 9],
    limits: SceneValidationLimits,
) -> Result<u64, AnimationAuthoringSemanticError> {
    let entities = checked_add(lengths[CLIPS], lengths[CHANNELS], "animation entities")?;
    let relations = lengths[CHANNELS]
        .checked_mul(2)
        .ok_or(overflow("animation relations"))?;
    let cells = lengths[TIMES..NAMES].iter().try_fold(0, |sum, &count| {
        checked_add(sum, count, "animation semantic cells")
    })?;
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
            AnimationAuthoringLimit::SemanticCells,
            cells,
            limits.max_payload_cells(),
        ),
    ] {
        if actual > maximum {
            return Err(AnimationAuthoringSemanticError::LimitExceeded {
                limit,
                actual,
                maximum,
            });
        }
    }
    Ok(cells)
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

fn next_curve<'input>(
    input: AnimationAuthoringBatch<'input>,
    storage: &AnimationStorage,
    clip: usize,
    channel: usize,
    curve: u32,
) -> Result<Option<(AnimationCurveAuthoring<'input>, &'input [f64])>, AnimationAuthoringSemanticError>
{
    use AnimationAuthoringSemanticError as Error;

    let index = curve as usize;
    if index < storage.curves.len() {
        return Ok(None);
    }
    let row = *input
        .curves()
        .get(index)
        .ok_or(Error::ChannelCurveOutOfRange {
            clip,
            channel,
            curve,
            curve_count: input.curves().len(),
        })?;
    if index != storage.curves.len() {
        return Err(Error::ChannelCurveOrder {
            clip,
            channel,
            expected: storage.curves.len() as u32,
            actual: curve,
        });
    }
    let time_track = row.time_track();
    let times =
        *input
            .time_tracks()
            .get(time_track as usize)
            .ok_or(Error::CurveTimeTrackOutOfRange {
                clip,
                channel,
                time_track,
                time_track_count: input.time_tracks().len(),
            })?;
    if time_track as usize > storage.time_tracks.len() {
        return Err(Error::CurveTimeTrackOrder {
            clip,
            channel,
            expected: storage.time_tracks.len() as u32,
            actual: time_track,
        });
    }
    validate_curve_header(clip, channel, row, times)?;
    Ok(Some((row, times)))
}

fn validate_curve_header(
    clip: usize,
    channel: usize,
    input: AnimationCurveAuthoring<'_>,
    times: &[f64],
) -> Result<(), AnimationAuthoringSemanticError> {
    if times.is_empty() {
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
    authored_node_count: usize,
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
    let stored = authoring_node_index(node.index(), authored_node_count).ok_or(
        AnimationAuthoringSemanticError::NodeTargetOutOfRange {
            clip,
            channel,
            node: node.index(),
            node_count: authored_node_count,
        },
    )?;
    Ok(match target {
        AnimationTargetAuthoring::NodeTranslation(_) => {
            StoredAnimationTarget::NodeTranslation(StoredNodeIndex(stored))
        }
        AnimationTargetAuthoring::NodeRotation(_) => {
            StoredAnimationTarget::NodeRotation(StoredNodeIndex(stored))
        }
        AnimationTargetAuthoring::NodeScale(_) => {
            StoredAnimationTarget::NodeScale(StoredNodeIndex(stored))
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

#[derive(Clone, Copy)]
struct CurveWriteSite {
    clip: usize,
    channel: usize,
    target: StoredAnimationTarget,
    kind: AnimationCurveKind,
    key_count: usize,
    value_count: usize,
}

#[allow(clippy::too_many_arguments)]
fn write_samples<C: TypedStorageBuildControl>(
    output: &mut Vec<f32>,
    plan: CapacityPlan,
    site: CurveWriteSite,
    part: AnimationSamplePart,
    source: &[f32],
    geometry: &GeometryStorage,
    deformation: &DeformationStorage,
    control: &mut C,
) -> Result<(), AnimationStorageBuildError<C::Error>> {
    let rotation = part == AnimationSamplePart::Values && site.kind == AnimationCurveKind::Rotation;
    for (scalar, &value) in source.iter().enumerate() {
        ensure_room(output, plan)?;
        control
            .run_unit(|| -> Result<(), AnimationStorageBuildError<C::Error>> {
                if !value.is_finite() {
                    return Err(
                        non_finite_sample(site, part, scalar, geometry, deformation)?.into(),
                    );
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
                        .is_admissible_rotation()
                    {
                        return Err(AnimationAuthoringSemanticError::ZeroLengthQuaternion {
                            clip: site.clip,
                            channel: site.channel,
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
fn non_finite_sample<E>(
    site: CurveWriteSite,
    part: AnimationSamplePart,
    scalar: usize,
    geometry: &GeometryStorage,
    deformation: &DeformationStorage,
) -> Result<AnimationAuthoringSemanticError, TypedStorageBuildError<E>> {
    let CurveWriteSite {
        clip,
        channel,
        target,
        kind,
        key_count,
        value_count,
    } = site;
    let target_kind = target.kind();
    if kind != target_kind {
        return Ok(AnimationAuthoringSemanticError::CurveTargetKindMismatch {
            clip,
            channel,
            curve_kind: kind,
            target_kind,
        });
    }
    let width = match target {
        StoredAnimationTarget::NodeTranslation(_) | StoredAnimationTarget::NodeScale(_) => 3,
        StoredAnimationTarget::NodeRotation(_) => 4,
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(mesh_instance)) => {
            let Some(instance) = geometry.mesh_instances().get(mesh_instance as usize) else {
                return Ok(
                    AnimationAuthoringSemanticError::MeshInstanceTargetOutOfRange {
                        clip,
                        channel,
                        mesh_instance,
                        mesh_instance_count: geometry.mesh_instances().len(),
                    },
                );
            };
            deformation
                .mesh_instance(geometry, mesh_instance as usize)
                .ok_or(TypedStorageBuildError::Invariant)?;
            geometry
                .logical_meshes()
                .get(instance.logical_mesh.0 as usize)
                .ok_or(TypedStorageBuildError::Invariant)?;
            let logical = deformation
                .logical_morph(geometry, instance.logical_mesh.0 as usize)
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
    let expected = usize_count(key_count, "animation sample shape").and_then(|keys| {
        keys.checked_mul(usize_count(width, "animation target width")?)
            .ok_or(overflow("animation sample shape"))
    });
    let expected = match expected {
        Ok(expected) => expected,
        Err(error) => return Ok(error),
    };
    if value_count as u64 != expected {
        return Ok(AnimationAuthoringSemanticError::ValueShape {
            clip,
            channel,
            expected,
            actual: value_count,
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
