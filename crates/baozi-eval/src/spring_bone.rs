//! Real-time Verlet physics solver for typed VRM SpringBone chains.

mod collider;

use baozi_core::{
    AuthoredTransform, Mat4, NodeId, Quat, Scene, SceneSpace, Vec3, WorldTransforms,
    vrm::{VrmSpecVersion, VrmSpringJoint},
};

use self::collider::{
    ColliderSpec, WorldCollider, eval_world_collider, parse_collider, push_out_of_collider,
};
use crate::{
    EvalError, ScenePose,
    constraints::{check_space, rotation},
};

const EPSILON_LEN: f32 = 1e-6;
const VRM0_TAIL_LENGTH: f32 = 0.07;

/// Stateful Verlet physics solver for typed VRM SpringBone chains in [`Scene::vrm`].
///
/// Supports both VRM 1.0 (`VRMC_springBone`) and VRM 0.x (`secondaryAnimation`) spring chains
/// across any orthogonal coordinate basis and positive length unit (matching `ConvertSpace`).
/// In un-normalized VRM 0.x scenes, a virtual tail extends 7 cm beyond the last joint in the
/// rest pose, including for single-joint chains, following the parent-to-joint direction or the
/// joint's local up axis.
///
/// Rebuild the solver after editing the scene's hierarchy, coordinate space, or spring
/// configuration.
#[derive(Debug, Clone)]
pub struct VrmSpringBoneSolver {
    node_count: usize,
    colliders: Vec<ColliderSpec>,
    chains: Vec<SpringChain>,
    live_worlds: Vec<Mat4>,
    world_colliders: Vec<WorldCollider>,
}

#[derive(Debug, Clone)]
struct SpringChain {
    center: Option<NodeId>,
    reference_center: Mat4,
    solved_center: Option<Mat4>,
    colliders: Vec<usize>,
    joints: Vec<JointSegment>,
}

#[derive(Debug, Clone)]
struct JointSegment {
    head: NodeId,
    tail: Option<NodeId>,
    parent: Option<NodeId>,
    intermediates: Vec<NodeId>,
    initial_local_rotation: Quat,
    rest_local_tail: Vec3,
    hit_radius: f32,
    stiffness: f32,
    gravity_power: f32,
    gravity_dir: Vec3,
    drag_force: f32,
    current_tail: Vec3,
    prev_tail: Vec3,
}

impl VrmSpringBoneSolver {
    /// Initializes spring chains and their stiffness directions from `scene` and `rest_pose`.
    ///
    /// Pass a `rest_pose` evaluated on `scene` (for example via [`ScenePose::from_rest`]).
    /// Scenes without [`Scene::vrm`] or without spring bone chains return an empty solver
    /// whose [`Self::step`] and [`Self::reset`] are validated no-ops.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::InvalidData`] if [`SceneSpace::unit_scale_to_meters`] is non-finite or
    /// nonpositive, if the scene's declared up and front axes are not orthogonal, if `rest_pose`
    /// does not match `scene`, or if spring configuration data is invalid.
    pub fn new(scene: &Scene, rest_pose: &ScenePose) -> Result<Self, EvalError> {
        check_spring_space(scene.space)?;
        rest_pose.check_scene_match(scene)?;

        let Some((spec_version, spring_bone)) = scene
            .vrm
            .as_deref()
            .and_then(|vrm| Some((vrm.spec_version, vrm.spring_bone.as_ref()?)))
        else {
            return Ok(Self {
                node_count: scene.nodes.len(),
                colliders: Vec::new(),
                chains: Vec::new(),
                live_worlds: Vec::new(),
                world_colliders: Vec::new(),
            });
        };

        let mut colliders = Vec::new();
        colliders.try_reserve_exact(spring_bone.colliders.len())?;
        for collider in &spring_bone.colliders {
            colliders.push(parse_collider(scene, collider)?);
        }
        for group in &spring_bone.collider_groups {
            for &index in &group.colliders {
                if (index as usize) >= colliders.len() {
                    return Err(EvalError::InvalidData(
                        "VRM collider group references an out-of-range collider",
                    ));
                }
            }
        }

        let worlds = rest_pose.worlds();
        let mut chains = Vec::new();
        chains.try_reserve_exact(spring_bone.springs.len())?;
        let uses_legacy_tail =
            spec_version == VrmSpecVersion::V0 && spring_bone.spec_version != "1.0";

        for spring in &spring_bone.springs {
            if let Some(center) = spring.center
                && scene.node(center).is_none()
            {
                return Err(EvalError::InvalidData(
                    "VRM spring center node is out of range",
                ));
            }
            let (reference_center, world_to_center) = center_frame(spring.center, worlds)?;

            let mut chain_colliders = Vec::new();
            for &group_index in &spring.collider_groups {
                let group = spring_bone
                    .collider_groups
                    .get(group_index as usize)
                    .ok_or(EvalError::InvalidData(
                        "VRM spring references an out-of-range collider group",
                    ))?;
                chain_colliders.try_reserve(group.colliders.len())?;
                for &collider_index in &group.colliders {
                    chain_colliders.push(collider_index as usize);
                }
            }

            for joint in &spring.joints {
                validate_joint(scene, joint)?;
            }

            let segment_count = if uses_legacy_tail {
                spring.joints.len()
            } else {
                spring.joints.len().saturating_sub(1)
            };
            let mut joints = Vec::new();
            joints.try_reserve_exact(segment_count)?;
            for (index, joint) in spring.joints.iter().take(segment_count).enumerate() {
                let tail = spring.joints.get(index + 1).map(|joint| joint.node);
                joints.push(JointSegment::new(
                    scene,
                    rest_pose,
                    joint,
                    tail,
                    world_to_center,
                )?);
            }
            chains.push(SpringChain {
                center: spring.center,
                reference_center,
                solved_center: None,
                colliders: chain_colliders,
                joints,
            });
        }

        let mut live_worlds = Vec::new();
        live_worlds.try_reserve_exact(scene.nodes.len())?;
        let mut world_colliders = Vec::new();
        world_colliders.try_reserve_exact(colliders.len())?;

        Ok(Self {
            node_count: scene.nodes.len(),
            colliders,
            chains,
            live_worlds,
            world_colliders,
        })
    }

    /// Resets all simulated tail positions and velocities to `pose` without reallocating.
    ///
    /// # Errors
    ///
    /// Returns an error for an incompatible scene space or pose, an invalid spring center
    /// transform, or a non-finite tail position.
    pub fn reset(&mut self, scene: &Scene, pose: &ScenePose) -> Result<(), EvalError> {
        check_spring_space(scene.space)?;
        self.check_match(scene, pose)?;
        let worlds = pose.worlds();
        for chain in &mut self.chains {
            let (reference_center, world_to_center) = center_frame(chain.center, worlds)?;
            for seg in &mut chain.joints {
                seg.reset(worlds, world_to_center)?;
            }
            chain.reference_center = reference_center;
            chain.solved_center = None;
        }
        Ok(())
    }

    /// Advances all spring chains by `dt_seconds`, updating local joint rotations,
    /// world transforms, and skinning palettes in `pose`.
    ///
    /// Skipped nodes contribute their sampled local transforms to the simulated segment.
    /// Tail history follows externally sampled center motion, excluding the solver's
    /// own changes to that center.
    ///
    /// When `dt_seconds == 0.0`, the solver validates its inputs and returns without
    /// modifying `pose`.
    ///
    /// # Errors
    ///
    /// Returns an error for a negative or non-finite `dt_seconds`, an incompatible scene
    /// space or pose, a non-invertible center, or a non-finite spring transform.
    pub fn step(
        &mut self,
        scene: &Scene,
        pose: &mut ScenePose,
        dt_seconds: f32,
    ) -> Result<(), EvalError> {
        if !dt_seconds.is_finite() {
            return Err(EvalError::NonFinite("VRM spring bone delta time"));
        }
        if dt_seconds < 0.0 {
            return Err(EvalError::InvalidData(
                "VRM spring bone delta time must be nonnegative",
            ));
        }
        check_spring_space(scene.space)?;
        self.check_match(scene, pose)?;
        if dt_seconds == 0.0 || self.chains.is_empty() {
            return Ok(());
        }

        self.live_worlds.clear();
        self.live_worlds
            .extend(pose.worlds().as_slice().iter().copied());
        self.world_colliders.clear();
        for collider in &self.colliders {
            self.world_colliders.push(eval_world_collider(
                collider,
                self.live_worlds[collider.node.index()],
            )?);
        }

        let basis = rotation::SceneBasis::from_space(scene.space);
        let length_eps = scene_length_eps(scene.space);
        for chain in &mut self.chains {
            let frame = chain.step_frame(pose)?;

            let locals = pose.locals_mut();
            for seg in &mut chain.joints {
                let head_index = seg.head.index();
                let parent_world = seg
                    .parent
                    .map_or(Mat4::IDENTITY, |parent| self.live_worlds[parent.index()]);
                locals[head_index] = seg.advance(
                    locals,
                    parent_world,
                    frame,
                    &self.world_colliders,
                    &chain.colliders,
                    dt_seconds,
                    basis,
                    length_eps,
                )?;
                // The next joint reads its parent's world transform during this step.
                let mut world = parent_world;
                for node in std::iter::once(seg.head).chain(seg.intermediates.iter().copied()) {
                    world = world * locals[node.index()].to_matrix();
                    if !world.is_finite() {
                        return Err(EvalError::NonFinite("VRM spring world transform"));
                    }
                    self.live_worlds[node.index()] = world;
                }
                // Refresh any collider attached to `seg.head` (or one of its descendants) so
                // subsequent segments in the chain observe the updated world collider transform.
                for &collider_idx in &chain.colliders {
                    let collider_node = self.colliders[collider_idx].node;
                    if let Some(updated_world) = recompute_if_descendant(
                        scene,
                        locals,
                        &self.live_worlds,
                        collider_node,
                        seg.head,
                    )? {
                        self.live_worlds[collider_node.index()] = updated_world;
                        self.world_colliders[collider_idx] =
                            eval_world_collider(&self.colliders[collider_idx], updated_world)?;
                    }
                }
            }
        }

        pose.update_worlds(scene, None)?;
        pose.spring_bones_applied = true;
        for chain in &mut self.chains {
            chain.solved_center = chain.center.map(|center| pose.worlds()[center]);
        }
        Ok(())
    }

    fn check_match(&self, scene: &Scene, pose: &ScenePose) -> Result<(), EvalError> {
        if scene.nodes.len() != self.node_count {
            return Err(EvalError::InvalidData(
                "VRM spring bone solver does not match the scene",
            ));
        }
        pose.check_scene_match(scene)
    }
}

impl SpringChain {
    fn step_frame(&mut self, pose: &ScenePose) -> Result<(Mat4, Mat4), EvalError> {
        let Some(center) = self.center else {
            return Ok((Mat4::IDENTITY, Mat4::IDENTITY));
        };
        let world = pose.worlds()[center];
        if !pose.spring_bones_applied || self.solved_center != Some(world) {
            self.reference_center = world;
        }
        Ok((self.reference_center, invert_center(self.reference_center)?))
    }
}

impl JointSegment {
    fn new(
        scene: &Scene,
        pose: &ScenePose,
        joint: &VrmSpringJoint,
        tail: Option<NodeId>,
        world_to_center: Mat4,
    ) -> Result<Self, EvalError> {
        let head = joint.node;
        let parent = scene[head].parent;
        if parent.is_some_and(|node| scene.node(node).is_none()) {
            return Err(EvalError::InvalidData(
                "VRM spring joint parent is out of range",
            ));
        }
        let worlds = pose.worlds();
        let head_world = worlds[head];
        let basis = rotation::SceneBasis::from_space(scene.space);
        let length_eps = scene_length_eps(scene.space);
        let initial_local_rotation = rotation::local_rotation(pose.locals()[head.index()], basis)?;
        let (intermediates, rest_local_tail) = if let Some(tail) = tail {
            let path = intermediate_path(scene, head, tail)?;
            let local_tail = tail_in_head_space(tail, &path, pose.locals());
            (path, local_tail)
        } else {
            let unit_scale = scene.space.unit_scale_to_meters.unwrap_or(1.0);
            let tail_length = (f64::from(VRM0_TAIL_LENGTH) / unit_scale) as f32;
            let up = basis.up;
            let local_tail = head_world.inverse().map_or(Vec3::ZERO, |inv| {
                let incoming = parent.map_or(Vec3::ZERO, |node| {
                    translation_of(head_world) - translation_of(worlds[node])
                });
                let fallback = head_world.transform_vector3(up).normalize_or_zero();
                let world_offset = normalize_or(incoming, fallback, length_eps) * tail_length;
                inv.transform_vector3(world_offset)
            });
            (Vec::new(), local_tail)
        };
        let mut segment = Self {
            head,
            tail,
            parent,
            intermediates,
            initial_local_rotation,
            rest_local_tail,
            hit_radius: joint.hit_radius,
            stiffness: joint.stiffness,
            gravity_power: joint.gravity_power,
            gravity_dir: Vec3::from(joint.gravity_dir),
            drag_force: joint.drag_force,
            current_tail: Vec3::ZERO,
            prev_tail: Vec3::ZERO,
        };
        segment.reset(worlds, world_to_center)?;
        Ok(segment)
    }

    fn reset(&mut self, worlds: &WorldTransforms, world_to_center: Mat4) -> Result<(), EvalError> {
        let tail_world = match self.tail {
            Some(node) => translation_of(worlds[node]),
            None => worlds[self.head].transform_point3(self.rest_local_tail),
        };
        let tail_center = world_to_center.transform_point3(tail_world);
        if !tail_center.is_finite() {
            return Err(EvalError::NonFinite("VRM spring tail position"));
        }
        self.current_tail = tail_center;
        self.prev_tail = tail_center;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn advance(
        &mut self,
        locals: &[AuthoredTransform],
        parent_world: Mat4,
        (center_to_world, world_to_center): (Mat4, Mat4),
        world_colliders: &[WorldCollider],
        collider_indices: &[usize],
        dt_seconds: f32,
        basis: rotation::SceneBasis,
        length_eps: f32,
    ) -> Result<AuthoredTransform, EvalError> {
        let head_local = locals[self.head.index()];
        let live_tail = self.tail.map_or(self.rest_local_tail, |tail| {
            tail_in_head_space(tail, &self.intermediates, locals)
        });
        let head_world = parent_world * head_local.to_matrix();
        let head_pos = translation_of(head_world);
        let live_world_vec = head_world.transform_vector3(live_tail);
        let bone_len = live_world_vec.length();
        if !bone_len.is_finite() || bone_len <= length_eps {
            return Ok(head_local);
        }
        let live_dir = live_world_vec * (1.0 / bone_len);
        let live_local_rot = rotation::local_rotation(head_local, basis)?;
        let rest_local =
            rotation::replace(head_local, live_local_rot, self.initial_local_rotation)?.to_matrix();
        let rest_local_tail_vec = rest_local.transform_vector3(live_tail);
        let local_len = rest_local_tail_vec.length();
        let rest_world_vec = (parent_world * rest_local).transform_vector3(self.rest_local_tail);
        let stiffness_dir = normalize_or(rest_world_vec, Vec3::ZERO, length_eps);

        let curr_tail_world = center_to_world.transform_point3(self.current_tail);
        let inertia_world = center_to_world
            .transform_vector3((self.current_tail - self.prev_tail) * (1.0 - self.drag_force));
        let stiffness_vec = stiffness_dir * (self.stiffness * dt_seconds);
        let external_vec = self.gravity_dir * (self.gravity_power * dt_seconds);

        let mut next_tail = curr_tail_world + inertia_world + stiffness_vec + external_vec;
        next_tail = constrain_bone_tail(
            head_pos,
            next_tail,
            parent_world,
            local_len,
            bone_len,
            live_dir,
            length_eps,
        );

        for _ in 0..3 {
            let mut collided = false;
            for &collider_idx in collider_indices {
                let collider = world_colliders[collider_idx];
                if let Some(pushed) = push_out_of_collider(
                    head_pos,
                    next_tail,
                    parent_world,
                    local_len,
                    bone_len,
                    self.hit_radius,
                    collider,
                    live_dir,
                    basis,
                    length_eps,
                ) {
                    next_tail = constrain_bone_tail(
                        head_pos,
                        pushed,
                        parent_world,
                        local_len,
                        bone_len,
                        live_dir,
                        length_eps,
                    );
                    collided = true;
                }
            }
            if !collided {
                break;
            }
        }

        let reference = normalize_or(rest_local_tail_vec, Vec3::ZERO, length_eps);
        let target_dir = normalize_or(next_tail - head_pos, live_dir, length_eps);
        let target = direction_in_parent(parent_world, target_dir).unwrap_or(reference);
        let delta = rotation::shortest_arc(reference, target, basis);
        let new_local_rot = (delta * self.initial_local_rotation)
            .normalize()
            .unwrap_or(self.initial_local_rotation);
        let new_local = rotation::replace(head_local, live_local_rot, new_local_rot)?;

        // Record solver history from the actual post-writeback tail position so inertia stays
        // consistent with the realized pose (including under non-uniform parent scales).
        let realized_tail = (parent_world * new_local.to_matrix()).transform_point3(live_tail);
        let next_tail_center = world_to_center.transform_point3(realized_tail);
        if !realized_tail.is_finite() || !next_tail_center.is_finite() {
            return Err(EvalError::NonFinite("VRM spring tail position"));
        }
        self.prev_tail = self.current_tail;
        self.current_tail = next_tail_center;
        Ok(new_local)
    }
}

fn recompute_if_descendant(
    scene: &Scene,
    locals: &[AuthoredTransform],
    live_worlds: &[Mat4],
    node: NodeId,
    ancestor: NodeId,
) -> Result<Option<Mat4>, EvalError> {
    if node == ancestor {
        return Ok(Some(live_worlds[ancestor.index()]));
    }
    let mut path = Vec::new();
    let mut cur = node;
    while let Some(parent) = scene[cur].parent {
        path.push(cur);
        if parent == ancestor {
            let mut world = live_worlds[ancestor.index()];
            for step in path.into_iter().rev() {
                world = world * locals[step.index()].to_matrix();
                if !world.is_finite() {
                    return Err(EvalError::NonFinite("VRM collider world transform"));
                }
            }
            return Ok(Some(world));
        }
        cur = parent;
    }
    Ok(None)
}

fn constrain_bone_tail(
    head_pos: Vec3,
    tail: Vec3,
    parent_world: Mat4,
    local_len: f32,
    bone_len: f32,
    live_dir: Vec3,
    length_eps: f32,
) -> Vec3 {
    if local_len.is_finite() && local_len > length_eps {
        let c0 = Vec3::new(
            parent_world.columns[0][0],
            parent_world.columns[0][1],
            parent_world.columns[0][2],
        );
        let c1 = Vec3::new(
            parent_world.columns[1][0],
            parent_world.columns[1][1],
            parent_world.columns[1][2],
        );
        let c2 = Vec3::new(
            parent_world.columns[2][0],
            parent_world.columns[2][1],
            parent_world.columns[2][2],
        );
        let max_c = c0.length().max(c1.length()).max(c2.length());
        let min_c = c0.length().min(c1.length()).min(c2.length());
        let non_uniform = max_c > 0.0 && (max_c - min_c) > max_c * 1e-4;
        if non_uniform && let Some(inv) = parent_world.inverse() {
            let local_vec = inv.transform_vector3(tail - head_pos);
            let len = local_vec.length();
            if len.is_finite() && len > length_eps {
                let constrained_local = local_vec * (local_len / len);
                let world_pos = head_pos + parent_world.transform_vector3(constrained_local);
                if world_pos.is_finite() {
                    return world_pos;
                }
            }
        }
    }
    constrain_length(head_pos, tail, bone_len, live_dir, length_eps)
}

fn tail_in_head_space(
    tail: NodeId,
    intermediates: &[NodeId],
    locals: &[AuthoredTransform],
) -> Vec3 {
    let point = translation_of(locals[tail.index()].to_matrix());
    intermediates.iter().rev().fold(point, |point, node| {
        locals[node.index()].to_matrix().transform_point3(point)
    })
}

fn direction_in_parent(parent: Mat4, world: Vec3) -> Option<Vec3> {
    let determinant = parent.determinant3x3_f64();
    if determinant == 0.0 {
        return None;
    }
    let world = world.to_array().map(f64::from);
    let parent_space = parent.normal_cofactor_f64().map(|column| {
        column
            .into_iter()
            .zip(world)
            .map(|(cofactor, direction)| cofactor * direction)
            .sum::<f64>()
    });
    let length = parent_space
        .iter()
        .map(|value| value * value)
        .sum::<f64>()
        .sqrt();
    (length > 0.0 && length.is_finite()).then(|| {
        Vec3::from(parent_space.map(|value| (value / length * determinant.signum()) as f32))
    })
}

fn check_spring_space(space: SceneSpace) -> Result<(), EvalError> {
    check_space(space)?;
    if space
        .unit_scale_to_meters
        .is_some_and(|scale| !scale.is_finite() || scale <= 0.0)
    {
        return Err(EvalError::InvalidData(
            "VRM spring bones require a positive finite unit scale",
        ));
    }
    Ok(())
}

fn intermediate_path(scene: &Scene, head: NodeId, tail: NodeId) -> Result<Vec<NodeId>, EvalError> {
    let mut path = Vec::new();
    let mut node = tail;
    for _ in 0..scene.nodes.len() {
        let Some(parent) = scene.node(node).and_then(|node| node.parent) else {
            break;
        };
        if parent == head {
            path.reverse();
            return Ok(path);
        }
        path.try_reserve(1)?;
        path.push(parent);
        node = parent;
    }
    Err(EvalError::InvalidData(
        "VRM spring tail joint must descend from its head joint",
    ))
}

fn validate_joint(scene: &Scene, joint: &VrmSpringJoint) -> Result<(), EvalError> {
    if scene.node(joint.node).is_none() {
        return Err(EvalError::InvalidData(
            "VRM spring joint node index is out of range",
        ));
    }
    check_nonneg_finite(joint.hit_radius, "VRM spring hit_radius")?;
    check_nonneg_finite(joint.stiffness, "VRM spring stiffness")?;
    check_nonneg_finite(joint.gravity_power, "VRM spring gravity_power")?;
    check_finite_vec(joint.gravity_dir, "VRM spring gravity_dir")?;
    if !joint.drag_force.is_finite() {
        return Err(EvalError::NonFinite("VRM spring drag_force"));
    }
    if !(0.0..=1.0).contains(&joint.drag_force) {
        return Err(EvalError::InvalidData(
            "VRM spring drag_force must be in [0, 1]",
        ));
    }
    Ok(())
}

fn scene_length_eps(space: SceneSpace) -> f32 {
    let unit_scale = space.unit_scale_to_meters.unwrap_or(1.0);
    let scaled = (f64::from(EPSILON_LEN) / unit_scale) as f32;
    if scaled.is_finite() && scaled > 0.0 {
        scaled
    } else {
        EPSILON_LEN
    }
}

fn constrain_length(
    head: Vec3,
    tail: Vec3,
    length: f32,
    fallback_dir: Vec3,
    length_eps: f32,
) -> Vec3 {
    let dir = normalize_or(tail - head, fallback_dir, length_eps);
    head + dir * length
}

fn normalize_or(vec: Vec3, fallback: Vec3, length_eps: f32) -> Vec3 {
    let len = vec.length();
    if len.is_finite() && len > length_eps {
        vec * (1.0 / len)
    } else {
        fallback
    }
}

fn center_frame(
    center: Option<NodeId>,
    worlds: &WorldTransforms,
) -> Result<(Mat4, Mat4), EvalError> {
    match center {
        Some(node) => {
            let world = worlds[node];
            Ok((world, invert_center(world)?))
        }
        None => Ok((Mat4::IDENTITY, Mat4::IDENTITY)),
    }
}

fn invert_center(world: Mat4) -> Result<Mat4, EvalError> {
    world.inverse().ok_or(EvalError::InvalidData(
        "VRM spring center transform is not invertible",
    ))
}

fn translation_of(matrix: Mat4) -> Vec3 {
    let [x, y, z, _] = matrix.columns[3];
    Vec3::new(x, y, z)
}

fn check_finite_vec(vec: [f32; 3], label: &'static str) -> Result<(), EvalError> {
    if vec.into_iter().all(f32::is_finite) {
        Ok(())
    } else {
        Err(EvalError::NonFinite(label))
    }
}

fn check_nonneg_finite(value: f32, label: &'static str) -> Result<(), EvalError> {
    if !value.is_finite() {
        return Err(EvalError::NonFinite(label));
    }
    if value < 0.0 {
        return Err(EvalError::InvalidData(label));
    }
    Ok(())
}
