use baozi_core::{AnimationClipId, CancellationToken, Scene};

use crate::{EvalError, SceneEvaluator, ScenePose, check_cancelled, checkpoint};

/// A scene-independent way to select an animation clip.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ClipSelector {
    /// Select the first clip, or the rest pose when there are no clips.
    #[default]
    DefaultFirst,
    /// Select by zero-based animation arena index.
    Index(usize),
    /// Select by exact, case-sensitive authored name.
    Name(String),
}

impl ClipSelector {
    /// Parses a decimal ASCII index, a `name:`-prefixed exact name, or a bare name.
    ///
    /// An empty argument or an index outside the platform's `usize` range is invalid.
    /// The `name:` prefix permits names made entirely of digits.
    pub fn parse_cli_arg(raw: &str) -> Result<Self, EvalError> {
        if let Some(name) = raw.strip_prefix("name:") {
            return Ok(Self::Name(name.into()));
        }
        if raw.is_empty() {
            return Err(EvalError::InvalidData("empty animation clip selector"));
        }
        if raw.bytes().all(|byte| byte.is_ascii_digit()) {
            return raw.parse().map(Self::Index).map_err(|_| {
                EvalError::InvalidData("animation clip index exceeds the platform index range")
            });
        }
        Ok(Self::Name(raw.into()))
    }
}

/// The rest pose or one animation sample to evaluate.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum PoseRequest {
    /// Use the authored pose.
    #[default]
    Rest,
    /// Sample a selected clip at the supplied time.
    AtTime {
        /// Animation to sample.
        clip: ClipSelector,
        /// Finite sample time in seconds.
        time_seconds: f64,
    },
}

/// Resolves a selector to a clip ID. The default selector may resolve to rest.
///
/// Returns a clip selection error for a missing, ambiguous, or out-of-range explicit selector.
pub fn resolve_clip(
    scene: &Scene,
    selector: &ClipSelector,
) -> Result<Option<AnimationClipId>, EvalError> {
    resolve(scene, selector, None)
}

fn resolve(
    scene: &Scene,
    selector: &ClipSelector,
    cancellation: Option<&CancellationToken>,
) -> Result<Option<AnimationClipId>, EvalError> {
    match selector {
        ClipSelector::DefaultFirst => Ok(scene.animations_iter().next().map(|(id, _)| id)),
        ClipSelector::Index(index) => scene
            .animations_iter()
            .nth(*index)
            .map(|(id, _)| Some(id))
            .ok_or(EvalError::ClipIndexOutOfRange {
                index: *index,
                count: scene.animations.len(),
            }),
        ClipSelector::Name(name) => {
            let mut found = None;
            for (id, clip) in scene.animations_iter() {
                checkpoint(cancellation, id.index())?;
                if clip.name.as_ref() == Some(name) && found.replace(id).is_some() {
                    return Err(EvalError::AmbiguousClipName(name.as_str().into()));
                }
            }
            found
                .map(Some)
                .ok_or_else(|| EvalError::ClipNotFound(name.as_str().into()))
        }
    }
}

/// Evaluates the requested pose into reusable storage and returns the sampled clip, if any.
///
/// Selection errors leave the pose untouched. Evaluation uses the supplied evaluator's options
/// and observes the same cancellation and buffer reuse rules as its direct entry points.
pub fn evaluate_pose_request(
    evaluator: &SceneEvaluator,
    scene: &Scene,
    request: &PoseRequest,
    pose: &mut ScenePose,
    cancellation: Option<&CancellationToken>,
) -> Result<Option<AnimationClipId>, EvalError> {
    check_cancelled(cancellation)?;
    if let PoseRequest::AtTime { clip, time_seconds } = request {
        if !time_seconds.is_finite() {
            return Err(EvalError::NonFinite("animation time"));
        }
        if let Some(id) = resolve(scene, clip, cancellation)? {
            evaluator.evaluate_clip_with_cancellation(
                scene,
                id,
                *time_seconds,
                pose,
                cancellation,
            )?;
            return Ok(Some(id));
        }
    }
    evaluator.evaluate_rest_with_cancellation(scene, pose, cancellation)?;
    Ok(None)
}
