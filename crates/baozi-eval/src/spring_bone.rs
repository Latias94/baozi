//! Real-time Verlet physics solver for typed VRM SpringBone chains.

use baozi_core::{
    AuthoredTransform, Mat4, NodeId, Quat, Scene, SceneSpace, Vec3, WorldTransforms,
    vrm::{VrmCollider, VrmSpecVersion, VrmSpringJoint},
};

use crate::{
    EvalError, ScenePose,
    constraints::{check_space, rotation},
};

const EPSILON_LEN: f32 = 1e-6;
const VRM0_TAIL_LENGTH: f32 = 0.07;

/// Stateful Verlet physics solver for typed VRM SpringBone chains in [`Scene::vrm`].
///
/// Supports both VRM 1.0 (`VRMC_springBone`) and normalized VRM 0.x (`secondaryAnimation`)
/// spring chains. In VRM 0.x, a virtual tail extends 7 cm beyond the last joint in the
/// rest pose, including for single-joint chains. It follows the direction from the joint's
/// parent, with the joint's local `+Y` as a fallback.
///
/// Retain the authored glTF coordinate basis and meter units. An unspecified unit scale
/// is treated as meters. Rebuild the solver after editing the scene's hierarchy or spring
/// configuration.
#[derive(Debug, Clone)]
pub struct VrmSpringBoneSolver {
    node_count: usize,
    colliders: Vec<ColliderSpec>,
    chains: Vec<SpringChain>,
    live_worlds: Vec<Mat4>,
    world_colliders: Vec<WorldCollider>,
}

#[derive(Debug, Clone, Copy)]
struct ColliderSpec {
    node: NodeId,
    shape: ColliderShapeSpec,
}

#[derive(Debug, Clone, Copy)]
enum ColliderShapeSpec {
    Sphere {
        offset: Vec3,
        radius: f32,
    },
    Capsule {
        offset: Vec3,
        tail: Vec3,
        radius: f32,
    },
}

#[derive(Debug, Clone, Copy)]
enum WorldCollider {
    Sphere { center: Vec3, radius: f32 },
    Capsule { head: Vec3, tail: Vec3, radius: f32 },
}

#[derive(Debug, Clone)]
struct SpringChain {
    center: Option<NodeId>,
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
    bone_axis: Vec3,
    degenerate: bool,
    hit_radius: f32,
    stiffness: f32,
    gravity_power: f32,
    gravity_dir: Vec3,
    drag_force: f32,
    current_tail: Vec3,
    prev_tail: Vec3,
}

impl VrmSpringBoneSolver {
    /// Initializes spring chains and rest-pose bone lengths from `scene` and `rest_pose`.
    ///
    /// Pass a `rest_pose` evaluated on `scene` (for example via [`ScenePose::from_rest`]).
    /// Scenes without [`Scene::vrm`] or without spring bone chains return an empty solver
    /// whose [`Self::step`] and [`Self::reset`] are validated no-ops.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::InvalidData`] if a specified [`SceneSpace::unit_scale_to_meters`]
    /// is non-finite or differs from `1.0` by more than `1e-4`. Also returns an error for
    /// an incompatible axis basis, a mismatched `rest_pose`, or invalid spring data.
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
            let world_to_center = center_inverse(spring.center, worlds)?;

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
            let world_to_center = center_inverse(chain.center, worlds)?;
            for seg in &mut chain.joints {
                seg.reset(worlds, world_to_center)?;
            }
        }
        Ok(())
    }

    /// Advances all spring chains by `dt_seconds`, updating local joint rotations,
    /// world transforms, and skinning palettes in `pose`.
    ///
    /// When `dt_seconds == 0.0`, the solver validates its inputs and returns without
    /// modifying `pose`.
    ///
    /// # Errors
    ///
    /// Returns an error for a negative or non-finite `dt_seconds`, an incompatible scene
    /// space or pose, or a non-finite spring transform.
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

        let locals = pose.locals_mut();
        for chain in &mut self.chains {
            let (center_to_world, world_to_center) =
                match chain.center {
                    Some(center) => {
                        let world = self.live_worlds[center.index()];
                        let inv = world.inverse().filter(|m| m.is_finite()).ok_or(
                            EvalError::InvalidData("VRM spring center transform is not invertible"),
                        )?;
                        (world, inv)
                    }
                    None => (Mat4::IDENTITY, Mat4::IDENTITY),
                };

            for seg in &mut chain.joints {
                let head_index = seg.head.index();
                let parent_world = seg
                    .parent
                    .map_or(Mat4::IDENTITY, |parent| self.live_worlds[parent.index()]);
                locals[head_index] = seg.advance(
                    locals[head_index],
                    parent_world,
                    (center_to_world, world_to_center),
                    &self.world_colliders,
                    &chain.colliders,
                    dt_seconds,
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
            }
        }

        pose.update_worlds(scene)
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
        let initial_local_rotation = rotation::local_rotation(pose.locals()[head.index()])?;
        let rest_local_tail = head_world.inverse().filter(|inv| inv.is_finite()).map_or(
            Vec3::ZERO,
            |inv| match tail {
                Some(node) => inv.transform_point3(translation_of(worlds[node])),
                None => {
                    let incoming = parent.map_or(Vec3::ZERO, |node| {
                        translation_of(head_world) - translation_of(worlds[node])
                    });
                    let fallback = head_world
                        .transform_vector3(Vec3::new(0.0, 1.0, 0.0))
                        .normalize_or_zero();
                    let world_offset = normalize_or(incoming, fallback) * VRM0_TAIL_LENGTH;
                    inv.transform_vector3(world_offset)
                }
            },
        );
        let bone_axis = normalize_or(rest_local_tail, Vec3::ZERO);
        let degenerate = bone_axis == Vec3::ZERO;
        let mut segment = Self {
            head,
            tail,
            parent,
            intermediates: match tail {
                Some(node) => intermediate_path(scene, head, node)?,
                None => Vec::new(),
            },
            initial_local_rotation,
            rest_local_tail: if degenerate {
                Vec3::ZERO
            } else {
                rest_local_tail
            },
            bone_axis,
            degenerate,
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

    fn advance(
        &mut self,
        head_local: AuthoredTransform,
        parent_world: Mat4,
        (center_to_world, world_to_center): (Mat4, Mat4),
        world_colliders: &[WorldCollider],
        collider_indices: &[usize],
        dt_seconds: f32,
    ) -> Result<AuthoredTransform, EvalError> {
        if self.degenerate {
            return Ok(head_local);
        }
        let live_local_rot = rotation::local_rotation(head_local)?;
        let rest_local =
            rotation::replace(head_local, live_local_rot, self.initial_local_rotation)?;
        let head_rest_world = parent_world * rest_local.to_matrix();
        let head_pos = translation_of(head_rest_world);
        let rest_world_vec = head_rest_world.transform_vector3(self.rest_local_tail);
        let bone_len = rest_world_vec.length();
        if !bone_len.is_finite() || bone_len <= EPSILON_LEN {
            return Ok(head_local);
        }
        let stiffness_dir = rest_world_vec * (1.0 / bone_len);

        let curr_tail_world = center_to_world.transform_point3(self.current_tail);
        let inertia_world = center_to_world
            .transform_vector3((self.current_tail - self.prev_tail) * (1.0 - self.drag_force));
        let stiffness_vec = stiffness_dir * (self.stiffness * dt_seconds);
        let external_vec = self.gravity_dir * (self.gravity_power * dt_seconds);

        let mut next_tail = curr_tail_world + inertia_world + stiffness_vec + external_vec;
        next_tail = constrain_length(head_pos, next_tail, bone_len, stiffness_dir);

        for _ in 0..3 {
            let mut collided = false;
            for &collider_idx in collider_indices {
                let collider = world_colliders[collider_idx];
                if let Some(pushed) = push_out_of_collider(next_tail, self.hit_radius, collider) {
                    next_tail = constrain_length(head_pos, pushed, bone_len, stiffness_dir);
                    collided = true;
                }
            }
            if !collided {
                break;
            }
        }

        let next_tail_center = world_to_center.transform_point3(next_tail);
        if !next_tail.is_finite() || !next_tail_center.is_finite() {
            return Err(EvalError::NonFinite("VRM spring tail position"));
        }
        self.prev_tail = self.current_tail;
        self.current_tail = next_tail_center;

        let target_dir = normalize_or(next_tail - head_pos, stiffness_dir);
        let parent_rot = rotation::matrix_rotation(parent_world).unwrap_or(Quat::IDENTITY);
        let rest_world_rot = (parent_rot * self.initial_local_rotation)
            .normalize()
            .unwrap_or(Quat::IDENTITY);
        let inv_rot = Mat4::from_trs(Vec3::ZERO, rest_world_rot.conjugate(), Vec3::ONE);
        let target_local = normalize_or(inv_rot.transform_vector3(target_dir), self.bone_axis);
        let delta = rotation::shortest_arc(self.bone_axis, target_local);
        let new_local_rot = (self.initial_local_rotation * delta)
            .normalize()
            .unwrap_or(self.initial_local_rotation);
        rotation::replace(head_local, live_local_rot, new_local_rot)
    }
}

fn check_spring_space(space: SceneSpace) -> Result<(), EvalError> {
    check_space(space)?;
    if space
        .unit_scale_to_meters
        .is_some_and(|scale| !scale.is_finite() || (scale - 1.0).abs() > 1e-4)
    {
        return Err(EvalError::InvalidData(
            "VRM spring bones require scene units in meters",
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

fn parse_collider(scene: &Scene, collider: &VrmCollider) -> Result<ColliderSpec, EvalError> {
    if scene.node(collider.node).is_none() {
        return Err(EvalError::InvalidData(
            "VRM collider node index is out of range",
        ));
    }
    let shape = match (&collider.shape.sphere, &collider.shape.capsule) {
        (Some(sphere), None) => {
            check_finite_vec(sphere.offset, "VRM collider offset")?;
            check_nonneg_finite(sphere.radius, "VRM collider radius")?;
            ColliderShapeSpec::Sphere {
                offset: Vec3::from(sphere.offset),
                radius: sphere.radius,
            }
        }
        (None, Some(capsule)) => {
            check_finite_vec(capsule.offset, "VRM collider offset")?;
            check_finite_vec(capsule.tail, "VRM collider tail")?;
            check_nonneg_finite(capsule.radius, "VRM collider radius")?;
            ColliderShapeSpec::Capsule {
                offset: Vec3::from(capsule.offset),
                tail: Vec3::from(capsule.tail),
                radius: capsule.radius,
            }
        }
        _ => {
            return Err(EvalError::InvalidData(
                "VRM collider must have exactly one sphere or capsule shape",
            ));
        }
    };
    Ok(ColliderSpec {
        node: collider.node,
        shape,
    })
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

fn eval_world_collider(spec: &ColliderSpec, world: Mat4) -> Result<WorldCollider, EvalError> {
    let scale = max_axis_scale(world);
    if !scale.is_finite() {
        return Err(EvalError::NonFinite("VRM collider scale"));
    }
    let collider = match spec.shape {
        ColliderShapeSpec::Sphere { offset, radius } => WorldCollider::Sphere {
            center: world.transform_point3(offset),
            radius: radius * scale,
        },
        ColliderShapeSpec::Capsule {
            offset,
            tail,
            radius,
        } => WorldCollider::Capsule {
            head: world.transform_point3(offset),
            tail: world.transform_point3(tail),
            radius: radius * scale,
        },
    };
    Ok(collider)
}

fn push_out_of_collider(tail: Vec3, hit_radius: f32, collider: WorldCollider) -> Option<Vec3> {
    let (closest, radius) = match collider {
        WorldCollider::Sphere { center, radius } => (center, radius),
        WorldCollider::Capsule {
            head,
            tail: end,
            radius,
        } => {
            let ab = end - head;
            let len_sq = ab.dot(ab);
            let t = if len_sq > 1e-12 {
                ((tail - head).dot(ab) / len_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (head + ab * t, radius)
        }
    };
    let min_dist = hit_radius + radius;
    let delta = tail - closest;
    let dist_sq = delta.dot(delta);
    if dist_sq >= min_dist * min_dist {
        return None;
    }
    let dist = dist_sq.sqrt();
    let normal = if dist > EPSILON_LEN {
        delta * (1.0 / dist)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    Some(closest + normal * min_dist)
}

fn constrain_length(head: Vec3, tail: Vec3, length: f32, fallback_dir: Vec3) -> Vec3 {
    let dir = normalize_or(tail - head, fallback_dir);
    head + dir * length
}

fn normalize_or(vec: Vec3, fallback: Vec3) -> Vec3 {
    let len = vec.length();
    if len.is_finite() && len > EPSILON_LEN {
        vec * (1.0 / len)
    } else {
        fallback
    }
}

fn center_inverse(center: Option<NodeId>, worlds: &WorldTransforms) -> Result<Mat4, EvalError> {
    match center {
        Some(node) => {
            worlds[node]
                .inverse()
                .filter(|m| m.is_finite())
                .ok_or(EvalError::InvalidData(
                    "VRM spring center transform is not invertible",
                ))
        }
        None => Ok(Mat4::IDENTITY),
    }
}

fn translation_of(matrix: Mat4) -> Vec3 {
    let [x, y, z, _] = matrix.columns[3];
    Vec3::new(x, y, z)
}

fn max_axis_scale(matrix: Mat4) -> f32 {
    let lens = [0, 1, 2].map(|i| {
        let [x, y, z, _] = matrix.columns[i];
        Vec3::new(x, y, z).length()
    });
    lens[0].max(lens[1]).max(lens[2])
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
