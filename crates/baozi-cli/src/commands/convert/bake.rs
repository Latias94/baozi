//! Sample an animation or rest pose and bake it within the geometry limits.

use std::error::Error;
use std::sync::Mutex;

use baozi::eval::{
    BakeErrorDetail, BakeOptions, ClipSelector, EvalError, PoseRequest, SceneEvaluator, ScenePose,
    evaluate_pose_request,
};
use baozi::postprocess::{PassContext, PostProcessErrorKind, UnifyAndJoinVertices};
use baozi::scene::Primitive;
use baozi::{CancellationToken, ImportLimits, Scene};

pub(super) fn bake(
    scene: &mut Scene,
    request: &PoseRequest,
    limits: ImportLimits,
    cancellation: &CancellationToken,
) -> Result<(), Box<dyn Error>> {
    if cancellation.is_cancelled() {
        return Err(EvalError::Cancelled.into());
    }
    scene.validate()?;
    let evaluator = SceneEvaluator::with_vrm_constraints(scene)
        .map_err(|error| format!("could not prepare VRM node constraints: {error}"))?;
    let selected = if scene.animations.is_empty()
        && matches!(
            request,
            PoseRequest::AtTime {
                clip: ClipSelector::Index(_),
                ..
            }
        ) {
        &PoseRequest::Rest
    } else {
        request
    };
    let mut pose = ScenePose::default();
    evaluate_pose_request(&evaluator, scene, selected, &mut pose, Some(cancellation))?;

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
