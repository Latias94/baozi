use baozi_core::{
    AnimationClipId, AuthoredTransform, Mat4, MeshInstanceId, Scene, SkinId, WorldTransformScratch,
    WorldTransforms,
};

use crate::{EvalError, animation};

/// Reusable storage for node transforms, per-instance morph weights, and skin palettes.
///
/// An empty pose can be filled by [`SceneEvaluator`]. Reuse it between samples of the same
/// scene to retain buffer capacity. Reinitialize it after editing the scene.
#[derive(Debug, Default)]
pub struct ScenePose {
    locals: Vec<AuthoredTransform>,
    worlds: WorldTransforms,
    traversal: WorldTransformScratch,
    weights: Vec<Vec<f32>>,
    palettes: Vec<Vec<Mat4>>,
    #[cfg(feature = "vrm")]
    constraint_worlds: Vec<Mat4>,
}

impl ScenePose {
    /// Initializes a pose using the scene's authored transforms and morph weights.
    /// Constraints are applied only by an evaluator configured with them.
    pub fn from_rest(scene: &Scene) -> Result<Self, EvalError> {
        let mut pose = Self::default();
        pose.reset_to_rest(scene)?;
        Ok(pose)
    }

    /// Replaces the current sample with the scene's authored pose, reusing its storage.
    ///
    /// On error the pose may be partially updated. Reset or evaluate it again before use.
    pub fn reset_to_rest(&mut self, scene: &Scene) -> Result<(), EvalError> {
        SceneEvaluator::new().evaluate_rest(scene, self)
    }

    /// Returns the sampled local transforms in node arena order.
    pub fn locals(&self) -> &[AuthoredTransform] {
        &self.locals
    }

    /// Returns the sampled local-to-world transforms in node arena order.
    pub fn worlds(&self) -> &WorldTransforms {
        &self.worlds
    }

    /// Moves the sampled local-to-world transforms out of this pose.
    pub fn into_worlds(self) -> WorldTransforms {
        self.worlds
    }

    /// Returns the sampled morph weights for one mesh instance, in mesh target order.
    pub fn morph_weights(&self, instance: MeshInstanceId) -> Option<&[f32]> {
        self.weights.get(instance.index()).map(Vec::as_slice)
    }

    /// Returns a skin's sampled `joint_world * inverse_bind` matrices in joint order.
    pub fn skin_palette(&self, skin: SkinId) -> Option<&[Mat4]> {
        self.palettes.get(skin.index()).map(Vec::as_slice)
    }

    fn reset_inputs(&mut self, scene: &Scene) -> Result<(), EvalError> {
        self.locals.clear();
        self.locals.try_reserve(scene.nodes.len())?;
        self.locals
            .extend(scene.nodes.iter().map(|node| node.transform));
        self.weights.try_reserve(
            scene
                .mesh_instances
                .len()
                .saturating_sub(self.weights.len()),
        )?;
        self.weights
            .resize_with(scene.mesh_instances.len(), Vec::new);
        for (weights, instance) in self.weights.iter_mut().zip(&scene.mesh_instances) {
            let mesh = scene.mesh(instance.mesh).ok_or(EvalError::InvalidData(
                "mesh instance references an unknown mesh",
            ))?;
            let authored = instance
                .morph_weights
                .as_deref()
                .unwrap_or(&mesh.default_morph_weights);
            if authored.len() != mesh.morph_targets.len() {
                return Err(EvalError::InvalidData(
                    "morph weight count does not match the mesh",
                ));
            }
            weights.clear();
            weights.try_reserve(authored.len())?;
            weights.extend_from_slice(authored);
        }
        Ok(())
    }

    fn update_worlds(&mut self, scene: &Scene) -> Result<(), EvalError> {
        if self.locals.iter().any(|local| !local.is_valid()) {
            return Err(EvalError::InvalidData("invalid sampled local transform"));
        }
        if self
            .weights
            .iter()
            .flatten()
            .any(|weight| !weight.is_finite())
        {
            return Err(EvalError::NonFinite("morph weight"));
        }
        scene.compute_world_transforms_into(&self.locals, &mut self.worlds, &mut self.traversal);
        if self.worlds.iter().any(|world| !world.is_finite()) {
            return Err(EvalError::NonFinite("world transform"));
        }
        self.palettes
            .try_reserve(scene.skins.len().saturating_sub(self.palettes.len()))?;
        self.palettes.resize_with(scene.skins.len(), Vec::new);
        for (skin, palette) in scene.skins.iter().zip(&mut self.palettes) {
            palette.clear();
            palette.try_reserve(skin.joints.len())?;
            skin.compute_palette(&self.worlds, None, palette)?;
        }
        Ok(())
    }
}

/// Samples animation and evaluates runtime geometry for a Baozi scene.
///
/// Validate a scene after edits before evaluating it. Evaluation checks references and
/// computed values used by the operation. A pose can be reused across frames.
///
/// ```
/// use baozi_core::{
///     AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
///     AnimationValues, Node, Scene, Vec3,
/// };
/// use baozi_eval::{SceneEvaluator, ScenePose};
///
/// let mut scene = Scene::new();
/// let root = scene.add_root_node(Node::new());
/// let channel = AnimationChannel::new(
///     AnimationTarget::NodeTranslation(root),
///     AnimationInterpolation::Linear,
///     vec![0.0, 1.0],
///     AnimationValues::Vec3(vec![[0.0; 3], [2.0, 0.0, 0.0]]),
/// );
/// let clip = scene.add_animation(AnimationClip::new(1.0, vec![channel]));
/// let mut pose = ScenePose::default();
/// SceneEvaluator::new().evaluate_clip(&scene, clip, 0.5, &mut pose)?;
/// assert_eq!(pose.worlds()[root].transform_point3(Vec3::ZERO), Vec3::new(1.0, 0.0, 0.0));
/// # Ok::<(), baozi_eval::EvalError>(())
/// ```
#[derive(Debug, Default)]
pub struct SceneEvaluator {
    #[cfg(feature = "vrm")]
    constraints: Option<crate::constraints::VrmConstraints>,
}

impl SceneEvaluator {
    /// Creates an evaluator for authored poses and animation clips.
    pub const fn new() -> Self {
        Self {
            #[cfg(feature = "vrm")]
            constraints: None,
        }
    }

    /// Prepares an evaluator with the VRM node constraints projected into this scene.
    ///
    /// Rebuild it after editing the node hierarchy or VRM projection. Retain the authored
    /// glTF coordinate basis so the constraint axes use the scene's local coordinates.
    #[cfg(feature = "vrm")]
    pub fn with_vrm_constraints(scene: &Scene) -> Result<Self, EvalError> {
        let constraints = crate::constraints::VrmConstraints::from_scene(scene)?;
        Ok(Self { constraints })
    }

    /// Evaluates the scene's authored pose and applies any configured constraints.
    pub fn evaluate_rest(&self, scene: &Scene, pose: &mut ScenePose) -> Result<(), EvalError> {
        pose.reset_inputs(scene)?;
        self.finish(scene, pose)
    }

    /// Samples one clip at a finite time in seconds and fills the supplied pose.
    ///
    /// Each channel applies its own extrapolation rule. Unsupported targets or invalid
    /// values return an error. On error the pose may be partially updated.
    pub fn evaluate_clip(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f64,
        pose: &mut ScenePose,
    ) -> Result<(), EvalError> {
        if !time_seconds.is_finite() {
            return Err(EvalError::NonFinite("animation time"));
        }
        let clip = scene.animation(clip).ok_or(EvalError::InvalidData(
            "animation clip index is out of range",
        ))?;
        pose.reset_inputs(scene)?;
        animation::sample(clip, time_seconds, &mut pose.locals, &mut pose.weights)?;
        self.finish(scene, pose)
    }

    fn finish(&self, scene: &Scene, pose: &mut ScenePose) -> Result<(), EvalError> {
        #[cfg(feature = "vrm")]
        if let Some(constraints) = &self.constraints {
            constraints.apply(scene, &mut pose.locals, &mut pose.constraint_worlds)?;
        }
        pose.update_worlds(scene)
    }
}
