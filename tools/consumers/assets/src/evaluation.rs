use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{
    AnimationClipId, AnimationPointerValue, GltfAnimationPointer, MeshInstanceId, Scene,
    WorldTransforms,
};

use crate::Result;

#[derive(Debug)]
pub struct EvaluatedDraw {
    pub instance: MeshInstanceId,
    pub primitive: usize,
    /// Whether the complete placement reflects a draw with no skin deformation.
    pub reflected_placement: bool,
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    /// World-space tangent directions and signs. Zero rows have no usable tangent frame.
    pub tangents: Option<Vec<[f32; 4]>>,
}

#[derive(Debug)]
pub struct EvaluatedScene {
    pub worlds: WorldTransforms,
    pub draws: Vec<EvaluatedDraw>,
    /// Effective visibility in node arena order.
    pub visible: Vec<bool>,
    /// Sampled glTF properties, including those outside the geometry pose.
    pub pointers: Vec<(GltfAnimationPointer, AnimationPointerValue)>,
}

/// Evaluates a base pose or one animation clip and returns visible world-space draw fields.
pub fn evaluate(scene: &Scene, clip: Option<usize>, time: f64) -> Result<EvaluatedScene> {
    scene.validate()?;
    if !time.is_finite() {
        return Err("animation time must be finite".into());
    }
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let pointers = match clip {
        Some(clip) => {
            let clip = AnimationClipId::try_from(clip)?;
            let pointers = evaluator.evaluate_pointers_at(scene, clip, time)?;
            evaluator.evaluate_clip(scene, clip, time, &mut pose)?;
            pointers
        }
        None => {
            evaluator.evaluate_rest(scene, &mut pose)?;
            Vec::new()
        }
    };
    let visible = scene.compute_effective_visibility_with(|id| pose.local_visibility()[id.index()]);
    let mut draws = Vec::new();
    for (id, instance) in scene.mesh_instances_iter() {
        if !visible[instance.node.index()] {
            continue;
        }
        let mesh = &scene[instance.mesh];
        let placements = instance.instance_transforms.as_ref().map_or(1, Vec::len);
        let count = placements
            .checked_mul(mesh.primitives.len())
            .ok_or("too many instanced draws")?;
        draws.try_reserve(count)?;
        for placement in 0..placements {
            for primitive in 0..mesh.primitives.len() {
                let mut out = EvaluatedPrimitive::default();
                evaluator.deform_primitive_at(scene, &pose, id, placement, primitive, &mut out)?;
                draws.push(EvaluatedDraw {
                    instance: id,
                    primitive,
                    reflected_placement: out.reflected_placement,
                    normals: out.take_normals(),
                    tangents: out.take_tangents(),
                    positions: out.positions,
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
