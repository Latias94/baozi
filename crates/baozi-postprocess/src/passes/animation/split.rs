mod cubic;
mod curves;

use std::collections::HashSet;

use baozi_core::{AnimationClip, AnimationMarker, Scene};

use self::curves::slice_channel;
use super::{canonical_zero, clamp_marker_duration};
use crate::{PassContext, PostProcessError, PostProcessPass};

const NAME: &str = "split_animation_clips";
const BOUNDARY_EPS: f64 = 1e-9;

/// Selects a source clip in `scene.animations` for [`SplitAnimationClips`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClipSelector {
    /// Zero-based index into `scene.animations`.
    Index(usize),
    /// Exact match against [`AnimationClip::name`]. Fails if multiple clips share the name.
    Name(String),
}

/// Specification for one sliced output clip extracted from a source clip.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ClipSplitSpec {
    /// Source clip to slice from.
    pub source: ClipSelector,
    /// Display name assigned to the generated clip.
    pub name: String,
    /// Inclusive start time in seconds on the source timeline.
    pub start_sec: f64,
    /// Inclusive end time in seconds on the source timeline (`>= start_sec`).
    pub end_sec: f64,
}

impl ClipSplitSpec {
    /// Creates a split specification using start and end times in seconds.
    pub fn new(
        source: ClipSelector,
        name: impl Into<String>,
        start_sec: f64,
        end_sec: f64,
    ) -> Self {
        Self {
            source,
            name: name.into(),
            start_sec,
            end_sec,
        }
    }

    /// Creates a split specification from frame numbers and a positive frames-per-second rate.
    pub fn from_frames(
        source: ClipSelector,
        name: impl Into<String>,
        start_frame: f64,
        end_frame: f64,
        fps: f64,
    ) -> Self {
        let (start_sec, end_sec) = if fps.is_finite() && fps > 0.0 {
            (start_frame / fps, end_frame / fps)
        } else {
            (f64::NAN, f64::NAN)
        };
        Self::new(source, name, start_sec, end_sec)
    }
}

/// Direct mutation counts from [`SplitAnimationClips`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SplitAnimationClipsStats {
    /// Number of sliced clips created.
    pub clips_created: usize,
    /// Number of consumed source clips removed (when `keep_sources` is `false`).
    pub source_clips_removed: usize,
}

/// Splits packed single-timeline [`AnimationClip`]s into independent clips by time or frame range.
///
/// Cut boundaries landing between keyframes are sampled exactly: `Linear` and `Slerp` interpolate
/// endpoints, `CubicSpline` evaluates exact Hermite values and per-second time derivatives, and
/// `Bezier` applies exact De Casteljau subdivision (preserving raw 4D polynomial components for
/// cubic quaternion curves so `baozi-eval` produces identical rotations). [`AnimationClip::markers`]
/// overlapping the cut range are sliced and rebased onto the output clip's `[0, duration]` timeline.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct SplitAnimationClips {
    /// Output clip slice specifications.
    pub specs: Vec<ClipSplitSpec>,
    /// Retain referenced source clips alongside the newly created slices (default `false`).
    pub keep_sources: bool,
}

impl SplitAnimationClips {
    /// Creates a pass from a list of split specifications.
    pub fn new(specs: Vec<ClipSplitSpec>) -> Self {
        Self {
            specs,
            keep_sources: false,
        }
    }

    /// Configures whether referenced source clips are retained.
    #[must_use]
    pub const fn with_keep_sources(mut self, value: bool) -> Self {
        self.keep_sources = value;
        self
    }

    /// Executes clip splitting and returns summary statistics.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<SplitAnimationClipsStats, PostProcessError> {
        ctx.check_cancelled()?;
        self.validate(scene)?;
        if self.specs.is_empty() {
            return Ok(SplitAnimationClipsStats::default());
        }

        let mut resolved = Vec::new();
        resolved.try_reserve_exact(self.specs.len())?;
        let mut consumed = HashSet::new();
        for spec in &self.specs {
            ctx.check_cancelled()?;
            let source_index = resolve_selector(scene, &spec.source)?;
            let clip = &scene.animations[source_index];
            if !clip.duration.is_finite() || clip.duration < 0.0 {
                return Err(PostProcessError::invalid(format!(
                    "source animation clip {source_index} has invalid duration {}",
                    clip.duration
                )));
            }
            if spec.end_sec > clip.duration + BOUNDARY_EPS {
                return Err(PostProcessError::invalid(format!(
                    "split end time {} exceeds source clip duration {} for clip {:?}",
                    spec.end_sec, clip.duration, spec.name
                )));
            }
            let start = canonical_zero(spec.start_sec.clamp(0.0, clip.duration));
            let end = canonical_zero(spec.end_sec.clamp(start, clip.duration));
            resolved.push((source_index, spec, start, end));
            consumed.insert(source_index);
        }

        let mut created = Vec::new();
        created.try_reserve_exact(resolved.len())?;
        for (source_index, spec, start, end) in resolved {
            ctx.check_cancelled()?;
            let source = &scene.animations[source_index];
            created.push(slice_clip(source, &spec.name, start, end, ctx)?);
        }

        let mut removed = 0usize;
        if !self.keep_sources {
            let mut idx = 0usize;
            scene.animations.retain(|_| {
                let drop = consumed.contains(&idx);
                idx += 1;
                removed += usize::from(drop);
                !drop
            });
        }
        let clips_created = created.len();
        scene.animations.try_reserve(clips_created)?;
        scene.animations.extend(created);
        Ok(SplitAnimationClipsStats {
            clips_created,
            source_clips_removed: removed,
        })
    }
}

impl PostProcessPass for SplitAnimationClips {
    fn name(&self) -> &'static str {
        NAME
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        // Only validate scene-independent configuration here; source clip lookup and
        // `clip.duration` range checks run in `run_with_stats` so earlier passes in a
        // `Pipeline` (such as `SanitizeAnimations`) can repair clip durations first.
        for spec in &self.specs {
            if spec.name.is_empty() {
                return Err(PostProcessError::invalid(
                    "split clip name must be nonempty",
                ));
            }
            if !spec.start_sec.is_finite()
                || !spec.end_sec.is_finite()
                || spec.start_sec < 0.0
                || spec.end_sec < spec.start_sec
            {
                return Err(PostProcessError::invalid(format!(
                    "invalid split time range [{}, {}] for clip {:?}",
                    spec.start_sec, spec.end_sec, spec.name
                )));
            }
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

fn resolve_selector(scene: &Scene, selector: &ClipSelector) -> Result<usize, PostProcessError> {
    match selector {
        ClipSelector::Index(index) => {
            if *index < scene.animations.len() {
                Ok(*index)
            } else {
                Err(PostProcessError::invalid(format!(
                    "split clip source index {index} is out of range"
                )))
            }
        }
        ClipSelector::Name(name) => {
            let mut matches = scene
                .animations
                .iter()
                .enumerate()
                .filter(|(_, clip)| clip.name.as_deref() == Some(name.as_str()))
                .map(|(idx, _)| idx);
            let Some(first) = matches.next() else {
                return Err(PostProcessError::invalid(format!(
                    "split clip source {name:?} was not found"
                )));
            };
            if matches.next().is_some() {
                return Err(PostProcessError::invalid(format!(
                    "split clip source {name:?} matches multiple clips; select by index"
                )));
            }
            Ok(first)
        }
    }
}

fn slice_clip(
    source: &AnimationClip,
    name: &str,
    start: f64,
    end: f64,
    ctx: &PassContext<'_>,
) -> Result<AnimationClip, PostProcessError> {
    let duration = canonical_zero((end - start).max(0.0));
    let mut channels = Vec::new();
    channels.try_reserve_exact(source.channels.len())?;
    for channel in &source.channels {
        ctx.check_cancelled()?;
        if let Some(sliced) = slice_channel(channel, start, end, ctx)? {
            channels.push(sliced);
        }
    }

    let mut markers = Vec::new();
    for marker in &source.markers {
        ctx.check_cancelled()?;
        if let Some(sliced) = slice_marker(marker, start, end, duration) {
            markers.try_reserve(1)?;
            markers.push(sliced);
        }
    }
    super::markers::sanitize_markers(&mut markers, duration, true, 0.0, ctx)?;

    let mut clip = AnimationClip::new(duration, channels);
    clip.name = Some(name.to_owned());
    clip.markers = markers;
    clip.metadata = source.metadata.clone();
    Ok(clip)
}

fn slice_marker(
    marker: &AnimationMarker,
    start: f64,
    end: f64,
    duration: f64,
) -> Option<AnimationMarker> {
    if marker.name.is_empty() || !marker.time.is_finite() {
        return None;
    }
    match marker.duration {
        None => {
            if marker.time < start - BOUNDARY_EPS || marker.time > end + BOUNDARY_EPS {
                return None;
            }
            let new_start = canonical_zero((marker.time - start).clamp(0.0, duration));
            let mut out = AnimationMarker::new(marker.name.clone(), new_start);
            out.metadata = marker.metadata.clone();
            Some(out)
        }
        Some(dur) => {
            if !dur.is_finite() || dur < 0.0 {
                return None;
            }
            let m_start = marker.time;
            let m_end = marker.time + dur;
            if !m_end.is_finite() || m_end < start - BOUNDARY_EPS || m_start > end + BOUNDARY_EPS {
                return None;
            }
            let new_start = canonical_zero((m_start.max(start) - start).clamp(0.0, duration));
            let raw_end = (m_end.min(end) - start).clamp(new_start, duration);
            let new_dur = clamp_marker_duration(new_start, raw_end - new_start, duration);
            let mut out =
                AnimationMarker::new(marker.name.clone(), new_start).with_duration(new_dur);
            out.metadata = marker.metadata.clone();
            Some(out)
        }
    }
}
