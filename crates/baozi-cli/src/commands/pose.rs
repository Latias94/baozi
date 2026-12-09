//! Common parsing and cancellable evaluation for CLI pose requests.

use baozi::eval::{
    ClipSelector, EvalError, PoseRequest, SceneEvaluator, ScenePose, evaluate_pose_request,
};
use baozi::scene::AnimationClipId;
use baozi::{CancellationToken, Scene};

pub(super) fn request(seconds: f64, clip: Option<&str>) -> Result<PoseRequest, EvalError> {
    let clip = clip
        .map(ClipSelector::parse_cli_arg)
        .transpose()?
        .unwrap_or_default();
    Ok(PoseRequest::AtTime {
        clip,
        time_seconds: seconds,
    })
}

pub(super) struct Sample {
    pub(super) pose: ScenePose,
    pub(super) clip: Option<AnimationClipId>,
}

pub(super) fn constrained_evaluator(
    scene: &Scene,
    cancellation: &CancellationToken,
) -> Result<SceneEvaluator, EvalError> {
    if cancellation.is_cancelled() {
        return Err(EvalError::Cancelled);
    }
    SceneEvaluator::with_vrm_constraints(scene)
}

pub(super) fn evaluate(
    evaluator: &SceneEvaluator,
    scene: &Scene,
    request: &PoseRequest,
    cancellation: &CancellationToken,
) -> Result<Sample, EvalError> {
    let mut pose = ScenePose::default();
    let clip = evaluate_pose_request(evaluator, scene, request, &mut pose, Some(cancellation))?;
    Ok(Sample { pose, clip })
}

pub(super) fn sample(
    scene: &Scene,
    seconds: f64,
    clip: Option<&str>,
    cancellation: &CancellationToken,
) -> Result<Sample, EvalError> {
    evaluate(
        &constrained_evaluator(scene, cancellation)?,
        scene,
        &request(seconds, clip)?,
        cancellation,
    )
}

pub(super) fn resolve_usd_clip_name(
    scene: &Scene,
    raw: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    match ClipSelector::parse_cli_arg(raw)? {
        ClipSelector::Name(name) => Ok(name),
        ClipSelector::Index(index) => {
            let clip = scene.animations.get(index).ok_or_else(|| {
                format!(
                    "OpenUSD animation clip index {index} out of range (scene has {} clip(s))",
                    scene.animations.len()
                )
            })?;
            clip.name.clone().ok_or_else(|| {
                format!(
                    "OpenUSD animation clip index {index} is unnamed; assign a clip name to select it with --clip"
                )
                .into()
            })
        }
        _ => Err(format!("unsupported OpenUSD animation clip selector {raw:?}").into()),
    }
}
