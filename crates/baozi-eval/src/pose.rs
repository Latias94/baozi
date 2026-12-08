use baozi_core::{
    AnimationClipId, AnimationPointerValue, AuthoredTransform, AuthoredTransform64,
    CancellationToken, GltfAnimationPointer, Mat4, MeshInstanceId, Node, Scene, SkinId,
    ValidationError, WorldTransformScratch, WorldTransforms,
};

use crate::{EvalError, animation, check_cancelled, checkpoint};

mod joint;

pub use joint::evaluate_joint_pose;
pub(crate) use joint::{
    JointCouplings, evaluate_joint_pose_into, prismatic_axis, validate_joint_scene,
};

/// Reusable storage for node transforms and visibility, per-instance morph weights, and skin palettes.
///
/// An empty pose can be filled by [`SceneEvaluator`]. Reuse it between samples of the same
/// scene to retain buffer capacity. Reinitialize it after editing the scene.
#[derive(Debug, Default)]
pub struct ScenePose {
    locals: Vec<AuthoredTransform>,
    // Keep driven locals in node order so WidePose can compose them before narrowing.
    joint_locals: Vec<(usize, [[f64; 4]; 4])>,
    visibility: Vec<bool>,
    worlds: WorldTransforms,
    traversal: WorldTransformScratch,
    weights: Vec<Vec<f32>>,
    palettes: Vec<Vec<Mat4>>,
    sampled_arenas: Option<[(usize, usize); 3]>,
    clip_sample: Option<(AnimationClipId, f64)>,
    #[cfg(feature = "vrm")]
    constraint_worlds: Vec<Mat4>,
    #[cfg(feature = "vrm")]
    pub(crate) spring_bones_applied: bool,
}

impl ScenePose {
    /// Initializes a pose using the scene's authored transforms and morph weights.
    /// Constraints are applied only by an evaluator configured with them.
    pub fn from_rest(scene: &Scene) -> Result<Self, EvalError> {
        let mut pose = Self::default();
        pose.reset_to_rest(scene)?;
        Ok(pose)
    }

    /// Prepares authored locals, visibility and morph weights for [`crate::WidePose`].
    /// The resulting sample does not contain narrow world transforms or skin palettes.
    pub fn prepare_rest_for_wide(
        scene: &Scene,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Self, EvalError> {
        let mut pose = Self::default();
        pose.reset_inputs(scene, cancellation)?;
        pose.validate_inputs(cancellation)?;
        pose.sampled_arenas = Some(scene_arenas(scene));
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

    pub(crate) fn exact_local(&self, index: usize, node: &Node) -> Option<AuthoredTransform64> {
        if let Ok(row) = self
            .joint_locals
            .binary_search_by_key(&index, |&(index, _)| index)
        {
            return Some(AuthoredTransform64::Matrix(self.joint_locals[row].1));
        }
        let exact = node.exact_transform_f64()?;
        let local = self.locals[index];
        if local == node.transform {
            return Some(exact);
        }
        // A sampled TRS can change some lanes and retain the exact authored rest in others.
        let AuthoredTransform64::Trs {
            translation,
            rotation,
            scale,
        } = exact
        else {
            return None;
        };
        let AuthoredTransform::Trs {
            translation: rest_t,
            rotation: rest_r,
            scale: rest_s,
        } = node.transform
        else {
            return None;
        };
        let AuthoredTransform::Trs {
            translation: t,
            rotation: r,
            scale: s,
        } = local
        else {
            return None;
        };
        Some(AuthoredTransform64::Trs {
            translation: if t == rest_t {
                translation
            } else {
                t.to_array().map(f64::from)
            },
            rotation: if r == rest_r {
                rotation
            } else {
                r.to_array().map(f64::from)
            },
            scale: if s == rest_s {
                scale
            } else {
                s.to_array().map(f64::from)
            },
        })
    }

    pub(crate) fn has_joint_motion(&self) -> bool {
        !self.joint_locals.is_empty()
    }

    /// Returns sampled local visibility in node arena order, before inheritance.
    pub fn local_visibility(&self) -> &[bool] {
        &self.visibility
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

    /// Borrows the sampled `joint_world * inverse_bind` matrices in skin joint order.
    ///
    /// These matrices map mesh-local bind positions to world space.
    /// Use [`Self::skin_palette_for_instance`] when a draw also applies its model transform.
    pub fn skin_palette_world(&self, skin: SkinId) -> Option<&[Mat4]> {
        self.palettes.get(skin.index()).map(Vec::as_slice)
    }

    /// Replaces `out` with `mesh_world_inverse * joint_world * inverse_bind` in skin joint order.
    ///
    /// `mesh_world` is the sampled world transform of the instance's owning node.
    /// Every batch placement shares this palette, even if the batch has no placements.
    /// After skinning, apply `mesh_world * placement_local` for each batch placement,
    /// or just `mesh_world` for an unbatched instance.
    ///
    /// An instance without a skin returns an empty palette. Capacity is reused, and
    /// `out` is empty on any error, including a non-finite matrix product.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsampled pose, mismatched scene arenas, an out-of-range
    /// instance, node, or skin, or a skinned node whose world transform has no finite inverse.
    /// Pass the same scene used to sample this pose. Sample it again after edits because
    /// the arena check does not track in-place changes.
    pub fn skin_palette_for_instance(
        &self,
        scene: &Scene,
        instance: MeshInstanceId,
        out: &mut Vec<Mat4>,
    ) -> Result<(), EvalError> {
        out.clear();
        if self.sampled_arenas != Some(scene_arenas(scene)) {
            return Err(EvalError::InvalidData("pose does not match the scene"));
        }
        let instance = scene.mesh_instance(instance).ok_or(EvalError::InvalidData(
            "mesh instance index is out of range",
        ))?;
        let mesh_world = self
            .worlds
            .get(instance.node)
            .ok_or(EvalError::InvalidData(
                "pose is missing the mesh node transform",
            ))?;
        let Some(skin) = instance.skin else {
            return Ok(());
        };
        let world_palette = self
            .skin_palette_world(skin)
            .filter(|palette| !palette.is_empty())
            .ok_or(EvalError::InvalidData("pose is missing the skin palette"))?;
        let mesh_world_inverse = mesh_world.inverse().ok_or(EvalError::InvalidData(
            "skin palette requires an invertible mesh node world transform",
        ))?;

        out.try_reserve(world_palette.len())?;
        for &world in world_palette {
            let local = mesh_world_inverse * world;
            if !local.is_finite() {
                out.clear();
                return Err(EvalError::NonFinite("mesh-local skin palette"));
            }
            out.push(local);
        }
        Ok(())
    }

    fn reset_inputs(
        &mut self,
        scene: &Scene,
        token: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        check_cancelled(token)?;
        self.sampled_arenas = None;
        self.clip_sample = None;
        self.joint_locals.clear();
        #[cfg(feature = "vrm")]
        {
            self.spring_bones_applied = false;
        }
        self.locals.clear();
        self.locals.try_reserve_exact(scene.nodes.len())?;
        self.visibility.clear();
        self.visibility.try_reserve_exact(scene.nodes.len())?;
        for chunk in scene.nodes.chunks(1024) {
            check_cancelled(token)?;
            for node in chunk {
                self.locals.push(node.transform);
                self.visibility.push(node.visible);
            }
        }
        resize_with_cancellation(
            &mut self.weights,
            scene.mesh_instances.len(),
            Vec::new,
            token,
        )?;
        for (index, (weights, instance)) in self
            .weights
            .iter_mut()
            .zip(&scene.mesh_instances)
            .enumerate()
        {
            checkpoint(token, index)?;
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
            weights.try_reserve_exact(authored.len())?;
            for chunk in authored.chunks(1024) {
                check_cancelled(token)?;
                weights.extend_from_slice(chunk);
            }
        }
        Ok(())
    }

    #[cfg(feature = "vrm")]
    pub(crate) fn locals_mut(&mut self) -> &mut [AuthoredTransform] {
        &mut self.locals
    }

    /// Checks the sampled inputs, which can also back a wide-only pose.
    pub(crate) fn check_scene_match(&self, scene: &Scene) -> Result<(), EvalError> {
        if self.sampled_arenas != Some(scene_arenas(scene))
            || self.locals.len() != scene.nodes.len()
            || self.visibility.len() != scene.nodes.len()
        {
            return Err(EvalError::InvalidData("pose does not match the scene"));
        }
        Ok(())
    }

    pub(crate) fn clip_sample(&self) -> Option<(AnimationClipId, f64)> {
        self.clip_sample
    }

    fn validate_inputs(&self, token: Option<&CancellationToken>) -> Result<(), EvalError> {
        for chunk in self.locals.chunks(1024) {
            check_cancelled(token)?;
            if chunk.iter().any(|local| !local.is_valid()) {
                return Err(EvalError::InvalidData("invalid sampled local transform"));
            }
        }
        check_cancelled(token)?;
        for (index, weights) in self.weights.iter().enumerate() {
            checkpoint(token, index)?;
            for chunk in weights.chunks(1024) {
                check_cancelled(token)?;
                if chunk.iter().any(|weight| !weight.is_finite()) {
                    return Err(EvalError::NonFinite("morph weight"));
                }
            }
        }
        check_cancelled(token)
    }

    pub(crate) fn update_worlds(
        &mut self,
        scene: &Scene,
        token: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        self.validate_inputs(token)?;
        scene.compute_world_transforms_into(&self.locals, &mut self.worlds, &mut self.traversal);
        for chunk in self.worlds.chunks(1024) {
            check_cancelled(token)?;
            if chunk.iter().any(|world| !world.is_finite()) {
                return Err(EvalError::NonFinite("world transform"));
            }
        }
        resize_with_cancellation(&mut self.palettes, scene.skins.len(), Vec::new, token)?;
        for (skin, palette) in scene.skins.iter().zip(&mut self.palettes) {
            check_cancelled(token)?;
            palette.clear();
            palette.try_reserve_exact(skin.joints.len())?;
            if token.is_none() {
                skin.compute_palette(&self.worlds, None, palette)?;
                continue;
            }
            if skin.joints.len() != skin.inverse_bind_matrices.len() {
                return Err(ValidationError::InvalidSkinPalette.into());
            }
            for (index, (&joint, &bind)) in skin
                .joints
                .iter()
                .zip(&skin.inverse_bind_matrices)
                .enumerate()
            {
                checkpoint(token, index)?;
                let world = self.worlds.get(joint).ok_or(ValidationError::InvalidId {
                    arena: "skin joint",
                    id: joint.0,
                })?;
                let matrix = world * bind;
                if !matrix.is_finite() {
                    return Err(ValidationError::NonFiniteValue("skin palette").into());
                }
                palette.push(matrix);
            }
        }
        check_cancelled(token)?;
        self.sampled_arenas = Some(scene_arenas(scene));
        Ok(())
    }
}

pub(crate) fn resize_with_cancellation<T>(
    out: &mut Vec<T>,
    len: usize,
    mut value: impl FnMut() -> T,
    token: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    check_cancelled(token)?;
    out.try_reserve_exact(len.saturating_sub(out.len()))?;
    while out.len() > len {
        check_cancelled(token)?;
        out.truncate(len.max(out.len().saturating_sub(1024)));
    }
    while out.len() < len {
        check_cancelled(token)?;
        out.resize_with(len.min(out.len().saturating_add(1024)), &mut value);
    }
    check_cancelled(token)
}

fn scene_arenas(scene: &Scene) -> [(usize, usize); 3] {
    [
        (scene.nodes.as_ptr().addr(), scene.nodes.len()),
        (
            scene.mesh_instances.as_ptr().addr(),
            scene.mesh_instances.len(),
        ),
        (scene.skins.as_ptr().addr(), scene.skins.len()),
    ]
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
#[non_exhaustive]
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

    /// Prepares an evaluator with the typed VRM node constraints in this scene.
    ///
    /// Rebuild it after editing the node hierarchy or constraint bindings. Retain the authored
    /// glTF coordinate basis so the constraint axes use the scene's local coordinates.
    #[cfg(feature = "vrm")]
    pub fn with_vrm_constraints(scene: &Scene) -> Result<Self, EvalError> {
        let constraints = crate::constraints::VrmConstraints::from_scene(scene)?;
        Ok(Self { constraints })
    }

    /// Evaluates the scene's authored pose and applies any configured constraints.
    pub fn evaluate_rest(&self, scene: &Scene, pose: &mut ScenePose) -> Result<(), EvalError> {
        self.evaluate_rest_with_cancellation(scene, pose, None)
    }

    /// Evaluates the rest pose while polling for cooperative cancellation.
    /// The pose may be partially updated on error.
    pub fn evaluate_rest_with_cancellation(
        &self,
        scene: &Scene,
        pose: &mut ScenePose,
        token: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        pose.reset_inputs(scene, token)?;
        self.finish(scene, pose, token, false)
    }

    /// Samples one clip at a finite time in seconds and fills the supplied pose.
    ///
    /// Each pose channel applies its own extrapolation rule, including glTF node visibility.
    /// Mimic joints follow the displacement of their leader in the sampled pose. Angular motion
    /// is measured as the principal rotation about the leader's axis from its authored rest.
    /// Other supported glTF pointers are evaluated independently through
    /// [`Self::evaluate_pointers_at`]. Unsupported pose targets, opaque pointers, or invalid pose
    /// values return an error. On error the pose may be partially updated.
    pub fn evaluate_clip(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f64,
        pose: &mut ScenePose,
    ) -> Result<(), EvalError> {
        self.evaluate_clip_with_cancellation(scene, clip, time_seconds, pose, None)
    }

    /// Samples a clip as in [`Self::evaluate_clip`], while polling for cooperative cancellation.
    pub fn evaluate_clip_with_cancellation(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f64,
        pose: &mut ScenePose,
        token: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        check_cancelled(token)?;
        if !time_seconds.is_finite() {
            return Err(EvalError::NonFinite("animation time"));
        }
        let clip_id = clip;
        let clip = scene.animation(clip_id).ok_or(EvalError::InvalidData(
            "animation clip index is out of range",
        ))?;
        pose.reset_inputs(scene, token)?;
        animation::sample(
            scene,
            clip,
            time_seconds,
            &mut pose.locals,
            &mut pose.weights,
            &mut pose.visibility,
            token,
        )?;
        check_cancelled(token)?;
        self.finish(scene, pose, token, true)?;
        check_cancelled(token)?;
        pose.clip_sample = Some((clip_id, time_seconds));
        Ok(())
    }

    /// Samples the supported glTF animation pointers in one clip at a finite time in seconds.
    ///
    /// Returns typed paths and values in clip order. A material with a static IOR of zero
    /// keeps that value and produces no IOR update. `SourceDefault` extrapolation uses the
    /// addressed scene property's authored value. The scene and its pose are read-only.
    /// The authored values used for the sample must be in the property's range, but finite
    /// spline and extrapolated results are returned without clamping.
    /// Boolean properties require STEP interpolation and one boolean value per key.
    /// Unrecognized pointers, missing properties and invalid samples return an error.
    pub fn evaluate_pointers_at(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f64,
    ) -> Result<Vec<(GltfAnimationPointer, AnimationPointerValue)>, EvalError> {
        let mut out = Vec::new();
        self.evaluate_pointers_into(scene, clip, time_seconds, &mut out)?;
        Ok(out)
    }

    /// Replaces `out` with the pointer samples, reusing its capacity.
    ///
    /// The buffer is empty on error. See [`Self::evaluate_pointers_at`] for sampling rules.
    pub fn evaluate_pointers_into(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f64,
        out: &mut Vec<(GltfAnimationPointer, AnimationPointerValue)>,
    ) -> Result<(), EvalError> {
        out.clear();
        if !time_seconds.is_finite() {
            return Err(EvalError::NonFinite("animation time"));
        }
        let clip = scene.animation(clip).ok_or(EvalError::InvalidData(
            "animation clip index is out of range",
        ))?;
        let result = animation::pointers::sample(clip, time_seconds, scene, out);
        if result.is_err() {
            out.clear();
        }
        result
    }

    fn finish(
        &self,
        scene: &Scene,
        pose: &mut ScenePose,
        token: Option<&CancellationToken>,
        sampled: bool,
    ) -> Result<(), EvalError> {
        check_cancelled(token)?;
        #[cfg(feature = "vrm")]
        if let Some(constraints) = &self.constraints {
            constraints.apply(scene, &mut pose.locals, &mut pose.constraint_worlds, token)?;
        }
        if sampled {
            joint::apply_animated_mimic(scene, pose, token)?;
        }
        pose.update_worlds(scene, token)
    }
}
