//! Typed animation authoring failures shared by construction and relation closure.

use std::error::Error;

use thiserror::Error;

use crate::animation::AnimationCurveKind;

use crate::canonical_scene::store::production::input::animation::AnimationTargetAuthoring;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum AnimationAuthoringLimit {
    Entities,
    Edges,
    SemanticCells,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum AnimationRateKind {
    Frames,
    Ticks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum AnimationSamplePart {
    Values,
    InTangents,
    OutTangents,
}

#[derive(Debug, Clone, Copy, Error)]
pub(in crate::canonical_scene::store) enum AnimationAuthoringSemanticError {
    #[error("animation authoring count for {collection} exceeds the u32 canonical domain")]
    CountDomainTooLarge { collection: &'static str },
    #[error("{limit:?} value {actual} exceeds limit {maximum}")]
    LimitExceeded {
        limit: AnimationAuthoringLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("animation authoring accounting overflowed for {dimension}")]
    AccountingOverflow { dimension: &'static str },
    #[error(
        "animation clip {clip} channel range starts at {actual}; canonical owner coverage expected {expected}"
    )]
    ClipChannelRangeOrder {
        clip: usize,
        expected: u32,
        actual: u32,
    },
    #[error("animation clip {clip} channel range exceeds channel count {channel_count}")]
    ClipChannelRangeOutOfBounds { clip: usize, channel_count: usize },
    #[error(
        "animation clip {clip} source index {actual} is not greater than previous source index {previous}"
    )]
    ClipSourceIndexOrder {
        clip: usize,
        previous: u32,
        actual: u32,
    },
    #[error(
        "animation channel {channel} source index {actual} is not greater than previous source index {previous}"
    )]
    ChannelSourceIndexOrder {
        channel: usize,
        previous: u32,
        actual: u32,
    },
    #[error("flat animation channel table has {unowned} rows without exactly one clip owner")]
    UnownedChannels { unowned: usize },
    #[error(
        "animation clip {clip} channel {channel} references curve {curve}, but only {curve_count} curves exist"
    )]
    ChannelCurveOutOfRange {
        clip: usize,
        channel: usize,
        curve: u32,
        curve_count: usize,
    },
    #[error(
        "animation clip {clip} channel {channel} first references curve {actual}; expected {expected}"
    )]
    ChannelCurveOrder {
        clip: usize,
        channel: usize,
        expected: u32,
        actual: u32,
    },
    #[error("animation curve table has {unowned} rows without a channel binding")]
    UnownedCurves { unowned: usize },
    #[error(
        "animation clip {clip} channel {channel} references time track {time_track}, but only {time_track_count} time tracks exist"
    )]
    CurveTimeTrackOutOfRange {
        clip: usize,
        channel: usize,
        time_track: u32,
        time_track_count: usize,
    },
    #[error(
        "animation clip {clip} channel {channel} first references time track {actual}; expected {expected}"
    )]
    CurveTimeTrackOrder {
        clip: usize,
        channel: usize,
        expected: u32,
        actual: u32,
    },
    #[error("animation time track table has {unowned} rows without a curve")]
    UnownedTimeTracks { unowned: usize },
    #[error(
        "animation clip {clip} channel {channel} binds a {curve_kind:?} curve to a {target_kind:?} target"
    )]
    CurveTargetKindMismatch {
        clip: usize,
        channel: usize,
        curve_kind: AnimationCurveKind,
        target_kind: AnimationCurveKind,
    },
    #[error("animation clip {clip} duration must be finite and non-negative")]
    InvalidDuration { clip: usize },
    #[error("animation clip {clip} has an invalid name: {source}")]
    InvalidClipName {
        clip: usize,
        #[source]
        source: crate::entity::EntityNameError,
    },
    #[error("animation clip {clip} {kind:?} rate must be finite and positive")]
    InvalidRate {
        clip: usize,
        kind: AnimationRateKind,
    },
    #[error("animation clip {clip} channel {channel} has no authored key time")]
    EmptyChannel { clip: usize, channel: usize },
    #[error("animation clip {clip} channel {channel} key time {key} is not finite")]
    NonFiniteTime {
        clip: usize,
        channel: usize,
        key: usize,
    },
    #[error(
        "animation clip {clip} channel {channel} key times {previous_key} and {key} are not strictly increasing"
    )]
    TimesNotStrictlyIncreasing {
        clip: usize,
        channel: usize,
        previous_key: usize,
        key: usize,
    },
    #[error(
        "animation clip {clip} channel {channel} targets node {node}, but only {node_count} authored nodes exist"
    )]
    NodeTargetOutOfRange {
        clip: usize,
        channel: usize,
        node: u32,
        node_count: usize,
    },
    #[error(
        "animation clip {clip} channel {channel} targets matrix-authored node {node} through a TRS channel"
    )]
    MatrixAuthoredNodeTarget {
        clip: usize,
        channel: usize,
        node: u32,
    },
    #[error(
        "animation clip {clip} channel {channel} targets mesh instance {mesh_instance}, but only {mesh_instance_count} instances exist"
    )]
    MeshInstanceTargetOutOfRange {
        clip: usize,
        channel: usize,
        mesh_instance: u32,
        mesh_instance_count: usize,
    },
    #[error(
        "animation clip {clip} channel {channel} targets mesh instance {mesh_instance} without logical morph targets"
    )]
    MorphTargetWidthZero {
        clip: usize,
        channel: usize,
        mesh_instance: u32,
    },
    #[error(
        "animation clip {clip} channel {channel} has {actual} value scalars; expected {expected}"
    )]
    ValueShape {
        clip: usize,
        channel: usize,
        expected: u64,
        actual: usize,
    },
    #[error("animation clip {clip} channel {channel} requires {part:?} for cubic interpolation")]
    MissingTangents {
        clip: usize,
        channel: usize,
        part: AnimationSamplePart,
    },
    #[error(
        "animation clip {clip} channel {channel} supplies {part:?} for non-cubic interpolation"
    )]
    UnexpectedTangents {
        clip: usize,
        channel: usize,
        part: AnimationSamplePart,
    },
    #[error(
        "animation clip {clip} channel {channel} has {actual} {part:?} scalars; expected {expected}"
    )]
    TangentShape {
        clip: usize,
        channel: usize,
        part: AnimationSamplePart,
        expected: u64,
        actual: usize,
    },
    #[error(
        "animation clip {clip} channel {channel} {part:?} sample {sample}, component {component} is not finite"
    )]
    NonFiniteSample {
        clip: usize,
        channel: usize,
        part: AnimationSamplePart,
        sample: usize,
        component: usize,
    },
    #[error("animation clip {clip} channel {channel} rotation sample {sample} has zero length")]
    ZeroLengthQuaternion {
        clip: usize,
        channel: usize,
        sample: usize,
    },
    #[error(
        "animation clip {clip} channel {duplicate_channel} duplicates channel {first_channel} target {target:?}"
    )]
    DuplicateTarget {
        clip: usize,
        target: AnimationTargetAuthoring,
        first_channel: usize,
        duplicate_channel: usize,
    },
}
#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum AnimationAuthoringFailure<E>
where
    E: Error + Send + Sync + 'static,
{
    #[error(transparent)]
    Semantic(#[from] AnimationAuthoringSemanticError),
    #[error("animation authoring validation control failed")]
    Control(#[source] E),
}
