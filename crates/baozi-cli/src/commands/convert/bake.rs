//! Sample an animation or rest pose and bake it within the geometry limits.

use std::error::Error;
use std::sync::Mutex;

use baozi::eval::{BakeErrorDetail, BakeOptions, EvalError, SceneEvaluator, ScenePose};
use baozi::postprocess::{PassContext, PostProcessErrorKind, UnifyAndJoinVertices};
use baozi::scene::{AnimationClipId, Primitive};
use baozi::{CancellationToken, ImportLimits, Scene};

pub(super) fn bake(
    scene: &mut Scene,
    seconds: f64,
    clip: Option<AnimationClipId>,
    limits: ImportLimits,
    cancellation: &CancellationToken,
) -> Result<(), Box<dyn Error>> {
    if cancellation.is_cancelled() {
        return Err(EvalError::Cancelled.into());
    }
    if !seconds.is_finite() {
        return Err("--bake-frame requires a finite time in seconds".into());
    }
    scene.validate()?;
    let evaluator = SceneEvaluator::with_vrm_constraints(scene)
        .map_err(|error| format!("could not prepare VRM node constraints: {error}"))?;
    let mut pose = ScenePose::default();
    if let Some(clip) = clip {
        evaluator
            .evaluate_clip(scene, clip, seconds, &mut pose)
            .map_err(|error| {
                if clip.index() == 0 {
                    format!("could not sample the first animation at {seconds}s: {error}")
                } else {
                    format!("could not sample animation clip {clip} at {seconds}s: {error}")
                }
            })?;
    } else {
        evaluator.evaluate_rest(scene, &mut pose)?;
    }

    let details = Mutex::new((None, Vec::new()));
    let report = |detail: BakeErrorDetail<'_>| {
        let mut details = details.lock().expect("bake error details lock");
        match detail {
            BakeErrorDetail::Location(location) => details.1.push(location.to_string()),
            BakeErrorDetail::Message(message) => details.0 = Some(message.to_string()),
            _ => {}
        }
    };
    let context = PassContext::default().with_cancellation(cancellation.clone());
    let unify = |primitive: &Primitive, vertices, indices| {
        UnifyAndJoinVertices::unify_primitive(primitive, vertices, indices, &context).map_err(
            |error| {
                report(BakeErrorDetail::Message(format_args!(
                    "vertex unification: {error}"
                )));
                match error.kind() {
                    PostProcessErrorKind::Cancelled => EvalError::Cancelled,
                    PostProcessErrorKind::Allocation(_) => EvalError::Allocation,
                    _ => EvalError::InvalidData("vertex unification"),
                }
            },
        )
    };
    let mut options = BakeOptions::default()
        .with_vertex_unifier(&unify)
        .with_error_details(&report);
    options.max_meshes = limits.max_meshes;
    options.max_vertices = limits.max_vertices;
    options.max_indices = limits.max_indices;
    options.cancellation = Some(cancellation.clone());

    *scene = evaluator
        .bake_pose_with(scene, &pose, &options)
        .map_err(|error| {
            let (message, mut locations) = details.into_inner().expect("bake error details lock");
            locations.reverse();
            locations.push(message.unwrap_or_else(|| error.to_string()));
            locations.join(": ")
        })?;
    Ok(())
}
