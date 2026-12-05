use baozi::eval::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{AnimationClipId, Scene, TopologyKind};
use baozi_asset_consumer::{EvaluatedDraw, EvaluatedScene};

use crate::{Error, ExplicitOrthoCamera, RenderMode, Result};

pub(super) fn evaluate(
    scene: &Scene,
    clip: Option<usize>,
    time: f64,
    camera: &ExplicitOrthoCamera,
    mode: RenderMode,
) -> Result<EvaluatedScene> {
    scene
        .validate()
        .map_err(|error| Error::Scene(error.to_string()))?;
    if !time.is_finite() {
        return Err(Error::Scene("animation time must be finite".into()));
    }
    let mut pose = ScenePose::default();
    let evaluator = SceneEvaluator::new();
    let pointers = if let Some(clip) = clip {
        let clip =
            AnimationClipId::try_from(clip).map_err(|error| Error::Scene(error.to_string()))?;
        evaluator
            .evaluate_clip(scene, clip, time, &mut pose)
            .map_err(eval_error)?;
        evaluator
            .evaluate_pointers_at(scene, clip, time)
            .map_err(eval_error)?
    } else {
        evaluator
            .evaluate_rest(scene, &mut pose)
            .map_err(eval_error)?;
        Vec::new()
    };
    let visible = scene.compute_effective_visibility_with(|id| pose.local_visibility()[id.index()]);
    let mut draws = Vec::new();
    let mut scratch = EvaluatedPrimitive::default();
    for (id, instance) in scene.mesh_instances_iter() {
        if !visible[instance.node.index()] {
            continue;
        }
        let placements = instance.instance_transforms.as_ref().map_or(1, Vec::len);
        for placement in 0..placements {
            for (primitive, source) in scene[instance.mesh].primitives.iter().enumerate() {
                let (normals, tangents) = if mode == RenderMode::Shaded {
                    evaluator
                        .deform_primitive_at(scene, &pose, id, placement, primitive, &mut scratch)
                        .map_err(eval_error)?;
                    (scratch.take_normals(), scratch.take_tangents())
                } else {
                    (None, None)
                };
                evaluator
                    .deform_positions_f64_at(scene, &pose, id, placement, primitive, &mut scratch)
                    .map_err(eval_error)?;
                let positions = scratch
                    .positions_f64()
                    .iter()
                    .map(|&point| camera.recenter(point))
                    .collect::<Result<_>>()?;
                let reflected_faces = if source.topology == TopologyKind::Triangles {
                    (0..source.face_count())
                        .map(|face| scratch.is_face_reflected(face))
                        .collect()
                } else {
                    Vec::new()
                };
                draws.push(EvaluatedDraw {
                    instance: id,
                    primitive,
                    reflected_faces,
                    positions,
                    normals,
                    tangents,
                });
            }
        }
    }
    Ok(EvaluatedScene {
        worlds: pose.into_worlds(),
        draws,
        visible,
        pointers,
    })
}

fn eval_error(error: EvalError) -> Error {
    Error::Scene(error.to_string())
}
