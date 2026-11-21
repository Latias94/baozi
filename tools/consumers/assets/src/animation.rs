use std::collections::{HashMap, HashSet};

use baozi::{
    AnimationChannelRef, AnimationCurveKind, AnimationExtrapolation, AnimationInterpolation,
    AnimationTarget, AnimationTimeDomain, MeshInstanceId, NodeId, ValidatedScene,
};

use crate::{
    ApplicationAsset, EvaluationError,
    buffers::{copy_name, copy_slice},
};

type Result<T> = std::result::Result<T, EvaluationError>;

/// An owned, immutable timeline in the clips' declared units.
#[derive(Debug, Clone)]
pub struct AnimationTimeTrack {
    times: Vec<f64>,
}

impl AnimationTimeTrack {
    pub fn try_new(times: Vec<f64>) -> Result<Self> {
        if times.is_empty()
            || times.iter().any(|time| !time.is_finite())
            || times.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(EvaluationError::InvalidAsset(
                "key times must be nonempty, finite and strictly increasing",
            ));
        }
        Ok(Self { times })
    }

    pub fn times(&self) -> &[f64] {
        &self.times
    }

    fn copy_from_scene(channel: AnimationChannelRef<'_>) -> crate::Result<Self> {
        Ok(Self {
            times: copy_slice(channel.key_times())?,
        })
    }
}

/// A key-major payload shared by any bindings that reference its asset-local index.
#[derive(Debug, Clone)]
pub struct AnimationCurve {
    kind: AnimationCurveKind,
    time_track: usize,
    interpolation: AnimationInterpolation,
    width: usize,
    values: Vec<f32>,
    tangents: Option<[Vec<f32>; 2]>,
}

impl AnimationCurve {
    /// Checks the scalar payload. Asset replacement checks its referenced time track and bindings.
    pub fn try_new(
        kind: AnimationCurveKind,
        time_track: usize,
        interpolation: AnimationInterpolation,
        width: usize,
        values: Vec<f32>,
        in_tangents: Option<Vec<f32>>,
        out_tangents: Option<Vec<f32>>,
    ) -> Result<Self> {
        let valid_width = match kind {
            AnimationCurveKind::Translation | AnimationCurveKind::Scale => width == 3,
            AnimationCurveKind::Rotation => width == 4,
            AnimationCurveKind::MorphWeights => width != 0,
        };
        if !valid_width || values.is_empty() || !values.len().is_multiple_of(width) {
            return Err(EvaluationError::InvalidAsset("invalid curve key layout"));
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err(EvaluationError::InvalidAsset("nonfinite curve key value"));
        }
        let tangents = match (interpolation, in_tangents, out_tangents) {
            (AnimationInterpolation::CubicSpline, Some(incoming), Some(outgoing))
                if [&incoming, &outgoing].into_iter().all(|row| {
                    row.len() == values.len() && row.iter().all(|value| value.is_finite())
                }) =>
            {
                Some([incoming, outgoing])
            }
            (AnimationInterpolation::CubicSpline, _, _) => {
                return Err(EvaluationError::InvalidAsset(
                    "cubic derivatives must be finite and match the key table",
                ));
            }
            (_, None, None) => None,
            _ => {
                return Err(EvaluationError::InvalidAsset(
                    "non-cubic curve has derivatives",
                ));
            }
        };
        Ok(Self {
            kind,
            time_track,
            interpolation,
            width,
            values,
            tangents,
        })
    }

    pub fn kind(&self) -> AnimationCurveKind {
        self.kind
    }

    /// Index into [`ApplicationAsset::animation_time_tracks`].
    pub fn time_track(&self) -> usize {
        self.time_track
    }

    pub fn interpolation(&self) -> AnimationInterpolation {
        self.interpolation
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn values(&self) -> &[f32] {
        &self.values
    }

    pub fn in_tangents(&self) -> Option<&[f32]> {
        self.tangents
            .as_ref()
            .map(|[incoming, _]| incoming.as_slice())
    }

    pub fn out_tangents(&self) -> Option<&[f32]> {
        self.tangents
            .as_ref()
            .map(|[_, outgoing]| outgoing.as_slice())
    }

    fn copy_from_scene(channel: AnimationChannelRef<'_>) -> crate::Result<Self> {
        let kind = match channel.target() {
            AnimationTarget::NodeTranslation(_) => AnimationCurveKind::Translation,
            AnimationTarget::NodeRotation(_) => AnimationCurveKind::Rotation,
            AnimationTarget::NodeScale(_) => AnimationCurveKind::Scale,
            AnimationTarget::MeshInstanceMorphWeights(_) => AnimationCurveKind::MorphWeights,
        };
        let tangents = match (channel.in_tangents(), channel.out_tangents()) {
            (Some(incoming), Some(outgoing)) => {
                Some([copy_slice(incoming)?, copy_slice(outgoing)?])
            }
            (None, None) => None,
            _ => return Err("Scene animation curve has incomplete derivatives".into()),
        };
        Ok(Self {
            kind,
            time_track: channel.time_track_index(),
            interpolation: channel.interpolation(),
            width: channel.value_width(),
            values: copy_slice(channel.values())?,
            tangents,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChannelTarget {
    Translation(usize),
    Rotation(usize),
    Scale(usize),
    MorphWeights(usize),
}

impl ChannelTarget {
    pub const fn kind(self) -> AnimationCurveKind {
        match self {
            Self::Translation(_) => AnimationCurveKind::Translation,
            Self::Rotation(_) => AnimationCurveKind::Rotation,
            Self::Scale(_) => AnimationCurveKind::Scale,
            Self::MorphWeights(_) => AnimationCurveKind::MorphWeights,
        }
    }

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Translation(index)
            | Self::Rotation(index)
            | Self::Scale(index)
            | Self::MorphWeights(index) => index,
        }
    }
}

/// Binds a shared curve to a target with its own pre/post behavior.
#[derive(Debug, Clone, Copy)]
pub struct Channel {
    pub target: ChannelTarget,
    /// Index into [`ApplicationAsset::animation_curves`].
    pub curve: usize,
    pub pre_extrapolation: AnimationExtrapolation,
    pub post_extrapolation: AnimationExtrapolation,
}

/// Authored clip and bindings in retained channel order.
#[derive(Debug, Clone)]
pub struct Clip {
    pub name: Option<String>,
    pub duration: f64,
    pub time_domain: AnimationTimeDomain,
    pub channels: Vec<Channel>,
}

#[derive(Debug, Default)]
pub(crate) struct AnimationStorage {
    time_tracks: Vec<AnimationTimeTrack>,
    curves: Vec<AnimationCurve>,
    clips: Vec<Clip>,
    sample_sources: Vec<Vec<SampleSources>>,
}

/// Earlier targets that have already sampled a curve at the selected time.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SampleSources {
    pub(crate) in_range: Option<ChannelTarget>,
    pub(crate) before: Option<ChannelTarget>,
    pub(crate) after: Option<ChannelTarget>,
}

impl ApplicationAsset {
    pub fn animations(&self) -> &[Clip] {
        &self.animations.clips
    }

    pub fn animation_time_tracks(&self) -> &[AnimationTimeTrack] {
        &self.animations.time_tracks
    }

    pub fn animation_curves(&self) -> &[AnimationCurve] {
        &self.animations.curves
    }

    /// Validates the supplied table relationships and installs them together on success.
    pub fn replace_animations(
        &mut self,
        time_tracks: Vec<AnimationTimeTrack>,
        curves: Vec<AnimationCurve>,
        clips: Vec<Clip>,
    ) -> Result<()> {
        for curve in &curves {
            let track = time_tracks
                .get(curve.time_track)
                .ok_or(EvaluationError::InvalidAsset(
                    "curve time track is out of range",
                ))?;
            if curve.width.checked_mul(track.times.len()) != Some(curve.values.len()) {
                return Err(EvaluationError::InvalidAsset(
                    "curve and time track key counts differ",
                ));
            }
        }
        validate_clips(self, &curves, &clips)?;
        let sample_sources = build_sample_sources(&clips)?;
        self.animations = AnimationStorage {
            time_tracks,
            curves,
            clips,
            sample_sources,
        };
        Ok(())
    }

    /// Replaces clip metadata and bindings atomically using the existing time tracks and curves.
    pub fn replace_animation_clips(&mut self, clips: Vec<Clip>) -> Result<()> {
        validate_clips(self, &self.animations.curves, &clips)?;
        let sample_sources = build_sample_sources(&clips)?;
        self.animations.clips = clips;
        self.animations.sample_sources = sample_sources;
        Ok(())
    }

    pub(crate) fn animation_sample_sources(&self, clip: usize) -> &[SampleSources] {
        &self.animations.sample_sources[clip]
    }

    pub(crate) fn copy_scene_animations(
        &mut self,
        scene: &ValidatedScene,
        nodes: &HashMap<NodeId, usize>,
        instances: &HashMap<MeshInstanceId, usize>,
    ) -> crate::Result<()> {
        let mut time_tracks = Vec::new();
        let mut curves: Vec<AnimationCurve> = Vec::new();
        let mut clips = Vec::new();
        clips.try_reserve_exact(scene.animation_clip_count())?;
        for clip in scene.animation_clips() {
            let mut channels = Vec::new();
            channels.try_reserve_exact(clip.channel_count())?;
            for channel in clip.channels() {
                let time_track = channel.time_track_index();
                let curve = channel.curve_index();
                // The Scene assigns backing indices in order of first reference.
                if time_track > time_tracks.len() || curve > curves.len() {
                    return Err("Scene animation backing index is out of order".into());
                }
                if time_track == time_tracks.len() {
                    time_tracks.try_reserve(1)?;
                    time_tracks.push(AnimationTimeTrack::copy_from_scene(channel)?);
                }
                if curve == curves.len() {
                    curves.try_reserve(1)?;
                    curves.push(AnimationCurve::copy_from_scene(channel)?);
                } else if curves[curve].time_track != time_track {
                    return Err("Scene animation curve references different time tracks".into());
                }
                let target = match channel.target() {
                    AnimationTarget::NodeTranslation(id) => ChannelTarget::Translation(nodes[&id]),
                    AnimationTarget::NodeRotation(id) => ChannelTarget::Rotation(nodes[&id]),
                    AnimationTarget::NodeScale(id) => ChannelTarget::Scale(nodes[&id]),
                    AnimationTarget::MeshInstanceMorphWeights(id) => {
                        ChannelTarget::MorphWeights(instances[&id])
                    }
                };
                channels.push(Channel {
                    target,
                    curve,
                    pre_extrapolation: channel.pre_extrapolation(),
                    post_extrapolation: channel.post_extrapolation(),
                });
            }
            clips.push(Clip {
                name: copy_name(clip.name())?,
                duration: clip.duration(),
                time_domain: clip.time_domain(),
                channels,
            });
        }
        let sample_sources = build_sample_sources(&clips)?;
        self.animations = AnimationStorage {
            time_tracks,
            curves,
            clips,
            sample_sources,
        };
        Ok(())
    }
}

pub(crate) fn time_rate(domain: AnimationTimeDomain) -> Option<f64> {
    match domain {
        AnimationTimeDomain::Seconds => Some(1.0),
        AnimationTimeDomain::Frames { rate } => Some(rate),
        AnimationTimeDomain::Ticks { rate } => rate,
    }
}

fn validate_clips(
    asset: &ApplicationAsset,
    curves: &[AnimationCurve],
    clips: &[Clip],
) -> Result<()> {
    for clip in clips {
        if !clip.duration.is_finite() || clip.duration < 0.0 {
            return Err(EvaluationError::InvalidAsset("invalid clip duration"));
        }
        if time_rate(clip.time_domain).is_some_and(|rate| !rate.is_finite() || rate <= 0.0) {
            return Err(EvaluationError::InvalidTimeRate);
        }

        let mut targets = HashSet::new();
        targets.try_reserve(clip.channels.len())?;
        for (index, channel) in clip.channels.iter().enumerate() {
            let invalid = |reason| EvaluationError::InvalidChannel {
                channel: index,
                reason,
            };
            let curve = curves
                .get(channel.curve)
                .ok_or_else(|| invalid("curve is out of range"))?;
            if curve.kind != channel.target.kind() {
                return Err(invalid("curve kind does not match the target"));
            }
            if !targets.insert(channel.target) {
                return Err(invalid("duplicate channel target"));
            }
            match channel.target {
                ChannelTarget::MorphWeights(instance) => {
                    let instance = asset
                        .instances
                        .get(instance)
                        .ok_or_else(|| invalid("instance target is out of range"))?;
                    let defaults = asset
                        .mesh_morph_weights
                        .get(instance.mesh)
                        .filter(|_| instance.mesh < asset.mesh_count())
                        .ok_or_else(|| invalid("instance mesh is out of range"))?;
                    if defaults.len() != curve.width {
                        return Err(invalid("curve width does not match the morph target"));
                    }
                }
                ChannelTarget::Translation(node)
                | ChannelTarget::Rotation(node)
                | ChannelTarget::Scale(node) => {
                    let target = asset
                        .nodes
                        .get(node)
                        .ok_or_else(|| invalid("node target is out of range"))?;
                    if target.transform.authored_trs().is_none() {
                        return Err(EvaluationError::MatrixAuthoredAnimation { node });
                    }
                }
            }
        }
    }
    Ok(())
}

fn build_sample_sources(clips: &[Clip]) -> Result<Vec<Vec<SampleSources>>> {
    let mut sources = Vec::new();
    sources.try_reserve_exact(clips.len())?;
    for clip in clips {
        if clip.channels.len() < 2 {
            sources.push(Vec::new());
            continue;
        }
        let mut uses = HashMap::<usize, SampleSources>::new();
        uses.try_reserve(clip.channels.len())?;
        let mut bindings = Vec::new();
        for (index, channel) in clip.channels.iter().enumerate() {
            let first = uses.entry(channel.curve).or_default();
            if first.in_range.is_some() {
                if bindings.is_empty() {
                    bindings.try_reserve_exact(clip.channels.len())?;
                    bindings.resize(clip.channels.len(), SampleSources::default());
                }
                bindings[index] = *first;
            }
            first.in_range.get_or_insert(channel.target);
            if channel.pre_extrapolation == AnimationExtrapolation::Constant {
                first.before.get_or_insert(channel.target);
            }
            if channel.post_extrapolation == AnimationExtrapolation::Constant {
                first.after.get_or_insert(channel.target);
            }
        }
        sources.push(bindings);
    }
    Ok(sources)
}
