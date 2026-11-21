use crate::animation::{
    AnimationCurveKind, AnimationExtrapolation, AnimationInterpolation, AnimationTimeDomain,
};

use super::geometry::AuthoringRange;
use super::{NodeLocalId, Presence};

/// Dense target identity within one source-shaped authoring batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnimationTargetAuthoring {
    NodeTranslation(NodeLocalId),
    NodeRotation(NodeLocalId),
    NodeScale(NodeLocalId),
    MeshInstanceMorphWeights(u32),
}

/// Key-major payload shared by channels with the same curve kind.
/// Each key uses three scalars for translation or scale, four for rotation, or
/// one per logical morph target for morph weights.
/// Rotation values retain authored XYZW components admitted by
/// [`crate::Quat::is_admissible_rotation`]. Cubic tangents retain finite raw derivatives
/// in each consuming clip's declared time domain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationCurveAuthoring<'a> {
    time_track: u32,
    kind: AnimationCurveKind,
    interpolation: AnimationInterpolation,
    values: &'a [f32],
    in_tangents: Presence<&'a [f32]>,
    out_tangents: Presence<&'a [f32]>,
}

impl<'a> AnimationCurveAuthoring<'a> {
    pub const fn new(
        time_track: u32,
        kind: AnimationCurveKind,
        interpolation: AnimationInterpolation,
        values: &'a [f32],
        in_tangents: Presence<&'a [f32]>,
        out_tangents: Presence<&'a [f32]>,
    ) -> Self {
        Self {
            time_track,
            kind,
            interpolation,
            values,
            in_tangents,
            out_tangents,
        }
    }

    pub(in crate::canonical_scene::store) const fn time_track(self) -> u32 {
        self.time_track
    }

    pub(in crate::canonical_scene::store) const fn kind(self) -> AnimationCurveKind {
        self.kind
    }

    pub(in crate::canonical_scene::store) const fn interpolation(self) -> AnimationInterpolation {
        self.interpolation
    }

    pub(in crate::canonical_scene::store) const fn values(self) -> &'a [f32] {
        self.values
    }

    pub(in crate::canonical_scene::store) const fn in_tangents(self) -> Presence<&'a [f32]> {
        self.in_tangents
    }

    pub(in crate::canonical_scene::store) const fn out_tangents(self) -> Presence<&'a [f32]> {
        self.out_tangents
    }
}

/// One binding of a curve to an authored target, with its own extrapolation.
/// Source indices increase within each clip, retaining gaps. Different clips may reuse them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimationChannelAuthoring {
    source_index: u32,
    target: AnimationTargetAuthoring,
    curve: u32,
    pre_extrapolation: AnimationExtrapolation,
    post_extrapolation: AnimationExtrapolation,
}

impl AnimationChannelAuthoring {
    pub const fn new(
        source_index: u32,
        target: AnimationTargetAuthoring,
        curve: u32,
        pre: AnimationExtrapolation,
        post: AnimationExtrapolation,
    ) -> Self {
        Self {
            source_index,
            target,
            curve,
            pre_extrapolation: pre,
            post_extrapolation: post,
        }
    }

    pub(in crate::canonical_scene::store) const fn source_index(self) -> u32 {
        self.source_index
    }

    pub(in crate::canonical_scene::store) const fn target(self) -> AnimationTargetAuthoring {
        self.target
    }

    pub(in crate::canonical_scene::store) const fn curve(self) -> u32 {
        self.curve
    }

    pub(in crate::canonical_scene::store) const fn pre_extrapolation(
        self,
    ) -> AnimationExtrapolation {
        self.pre_extrapolation
    }

    pub(in crate::canonical_scene::store) const fn post_extrapolation(
        self,
    ) -> AnimationExtrapolation {
        self.post_extrapolation
    }
}

/// One source animation clip retaining a contiguous range in the batch's channel table.
/// The range uses retained row offsets, independently of clip-local channel source indices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationClipAuthoring<'a> {
    source_index: u32,
    name: Presence<&'a str>,
    duration: f64,
    time_domain: AnimationTimeDomain,
    channels: AuthoringRange,
}

impl<'a> AnimationClipAuthoring<'a> {
    pub const fn new(
        source_index: u32,
        duration: f64,
        time_domain: AnimationTimeDomain,
        channels: AuthoringRange,
    ) -> Self {
        Self {
            source_index,
            name: Presence::Absent,
            duration,
            time_domain,
            channels,
        }
    }

    /// Borrows an authored name without copying, including an explicitly authored empty string.
    ///
    /// Submission validates the display text and meters its retained UTF-8 bytes.
    pub const fn with_name(mut self, name: &'a str) -> Self {
        self.name = Presence::Present(name);
        self
    }

    pub(in crate::canonical_scene::store) const fn name(self) -> Presence<&'a str> {
        self.name
    }

    pub(in crate::canonical_scene::store) const fn source_index(self) -> u32 {
        self.source_index
    }

    pub(in crate::canonical_scene::store) const fn duration(self) -> f64 {
        self.duration
    }

    pub(in crate::canonical_scene::store) const fn time_domain(self) -> AnimationTimeDomain {
        self.time_domain
    }

    pub const fn channels(self) -> AuthoringRange {
        self.channels
    }
}

/// Borrowed animation-domain input supplied by a format adapter.
/// Curve and time-track indices are dense, in order of first use by channels and
/// curves respectively. Later users may reference any earlier row in the batch.
/// Every curve and time track must be referenced.
#[derive(Debug, Clone, Copy)]
pub struct AnimationAuthoringBatch<'a> {
    clips: &'a [AnimationClipAuthoring<'a>],
    channels: &'a [AnimationChannelAuthoring],
    curves: &'a [AnimationCurveAuthoring<'a>],
    time_tracks: &'a [&'a [f64]],
}

impl<'a> AnimationAuthoringBatch<'a> {
    pub const fn empty() -> Self {
        Self::new(&[], &[], &[], &[])
    }

    pub const fn new(
        clips: &'a [AnimationClipAuthoring<'a>],
        channels: &'a [AnimationChannelAuthoring],
        curves: &'a [AnimationCurveAuthoring<'a>],
        time_tracks: &'a [&'a [f64]],
    ) -> Self {
        Self {
            clips,
            channels,
            curves,
            time_tracks,
        }
    }

    pub(in crate::canonical_scene::store) const fn is_empty(self) -> bool {
        self.clips.is_empty()
            && self.channels.is_empty()
            && self.curves.is_empty()
            && self.time_tracks.is_empty()
    }

    pub const fn clips(self) -> &'a [AnimationClipAuthoring<'a>] {
        self.clips
    }

    pub const fn channels(self) -> &'a [AnimationChannelAuthoring] {
        self.channels
    }

    pub const fn curves(self) -> &'a [AnimationCurveAuthoring<'a>] {
        self.curves
    }

    pub const fn time_tracks(self) -> &'a [&'a [f64]] {
        self.time_tracks
    }
}
