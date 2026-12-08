use std::collections::{BTreeMap, HashMap};

use baozi_core::{
    AuthoredTransform, CancellationToken, KinematicJoint, KinematicJointKind, Mat4, Node, Scene,
};

use super::ScenePose;
use crate::{EvalError, check_cancelled, checkpoint};

/// Evaluates joint motion from the scene's authored rest pose.
///
/// Keys are exact joint names. Omitted joints stay at zero displacement. Revolute and
/// continuous values are in radians, and prismatic values are in meters. The resulting
/// transforms use scene length units.
/// Each local transform is composed as `T_rest * T_joint(q)`. Joint limits do not clamp
/// the requested values. A mimic joint always uses its leader's displacement, including when
/// a value for the follower is supplied or the leader is omitted. Authored visibility, morph
/// weights, and skin bindings are retained.
/// Prismatic distances use the axis length in the authored world transform and the scene's
/// meters per unit.
///
/// # Errors
///
/// Returns an error for an invalid scene, an unknown joint name, a non-finite value,
/// nonzero motion on a fixed joint, an unrepresentable transform, or cancellation.
pub fn evaluate_joint_pose(
    scene: &Scene,
    joint_values: &BTreeMap<&str, f64>,
    cancellation: Option<&CancellationToken>,
) -> Result<ScenePose, EvalError> {
    validate_joint_scene(scene, cancellation)?;
    let mut pose = ScenePose::default();
    let meters_per_unit = scene.space.unit_scale_to_meters.unwrap_or(1.0);
    if !meters_per_unit.is_finite() || meters_per_unit <= 0.0 {
        return Err(EvalError::InvalidData(
            "joint poses require a positive finite meter scale",
        ));
    }
    evaluate_joint_pose_into(
        scene,
        joint_values.len(),
        |name| joint_values.get(name).copied(),
        meters_per_unit,
        &mut pose,
        &mut JointCouplings::new(scene, cancellation)?,
        cancellation,
    )?;
    Ok(pose)
}

pub(crate) struct JointCouplings {
    order: Vec<(usize, usize)>,
    values: Vec<f64>,
}

impl JointCouplings {
    /// Bounds transient index storage as well as the live coupling state.
    pub(crate) const BYTES_PER_NODE: usize = 2 * size_of::<(&'static str, usize)>()
        + size_of::<Option<usize>>()
        + size_of::<(usize, usize)>()
        + size_of::<f64>()
        + 2;

    pub(crate) fn new(
        scene: &Scene,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Self, EvalError> {
        let mut result = Self {
            order: Vec::new(),
            values: Vec::new(),
        };
        let mut count = 0;
        for (index, node) in scene.nodes.iter().enumerate() {
            checkpoint(cancellation, index)?;
            count += usize::from(
                node.joint
                    .as_ref()
                    .is_some_and(|joint| joint.mimic.is_some()),
            );
        }
        if count == 0 {
            return Ok(result);
        }
        let len = scene.nodes.len();
        let mut names = HashMap::new();
        names.try_reserve(len)?;
        for (id, node) in scene.nodes_iter() {
            checkpoint(cancellation, id.index())?;
            if let Some(joint) = &node.joint {
                names.insert(joint.name.as_str(), id.index());
            }
        }
        let mut leaders = Vec::new();
        leaders.try_reserve_exact(len)?;
        for (index, node) in scene.nodes.iter().enumerate() {
            checkpoint(cancellation, index)?;
            let mimic = node.joint.as_ref().and_then(|joint| joint.mimic.as_ref());
            leaders.push(mimic.map(|mimic| names[mimic.joint.as_str()]));
        }
        result.order.try_reserve_exact(count)?;
        for start in 0..len {
            checkpoint(cancellation, start)?;
            let first = result.order.len();
            let mut follower = start;
            // Validation has already ruled out cycles and missing leaders.
            while let Some(leader) = leaders[follower].take() {
                checkpoint(cancellation, result.order.len())?;
                result.order.push((follower, leader));
                follower = leader;
            }
            result.order[first..].reverse();
        }
        result.values.try_reserve_exact(len)?;
        result.values.resize(len, 0.0);
        Ok(result)
    }

    pub(crate) fn followers<'scene>(
        &self,
        scene: &'scene Scene,
    ) -> impl Iterator<Item = (&'scene str, f64)> {
        self.order.iter().map(move |&(index, _)| {
            let joint = scene.nodes[index]
                .joint
                .as_ref()
                .expect("mapped follower joint");
            (joint.name.as_str(), self.values[index])
        })
    }

    fn resolve(
        &mut self,
        scene: &Scene,
        joint_value: &impl Fn(&str) -> Option<f64>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        for (index, (node, value)) in scene.nodes.iter().zip(&mut self.values).enumerate() {
            checkpoint(cancellation, index)?;
            *value = node
                .joint
                .as_ref()
                .and_then(|joint| joint_value(&joint.name))
                .unwrap_or(0.0);
            if !value.is_finite() {
                return Err(EvalError::NonFinite("joint value"));
            }
        }
        self.propagate(scene, cancellation)
    }

    fn propagate(
        &mut self,
        scene: &Scene,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        for (index, &(follower, leader)) in self.order.iter().enumerate() {
            checkpoint(cancellation, index)?;
            let joint = scene.nodes[follower]
                .joint
                .as_ref()
                .expect("mapped follower joint");
            let mimic = joint.mimic.as_ref().expect("mapped mimic dependency");
            let leader_joint = scene.nodes[leader]
                .joint
                .as_ref()
                .expect("mapped leader joint");
            let offset = mimic.displacement_offset(leader_joint, joint);
            let value = mimic.multiplier * self.values[leader] + offset;
            if !value.is_finite() {
                return Err(EvalError::NonFinite("mimic joint value"));
            }
            self.values[follower] = value;
        }
        Ok(())
    }
}

pub(super) fn apply_animated_mimic(
    scene: &Scene,
    pose: &mut ScenePose,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(cancellation, index)?;
        if node
            .joint
            .as_ref()
            .is_some_and(|joint| joint.mimic.is_some())
        {
            return apply_couplings_to_sample(scene, pose, cancellation);
        }
    }
    Ok(())
}

fn apply_couplings_to_sample(
    scene: &Scene,
    pose: &mut ScenePose,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    validate_joint_scene(scene, cancellation)?;
    let mut couplings = JointCouplings::new(scene, cancellation)?;
    let units = scene.space.unit_scale_to_meters.unwrap_or(1.0);
    // Sample independent leaders once. The shared solver fills all followers
    // in dependency order, including leaders that are themselves followers.
    couplings.values.fill(f64::NAN);
    for (index, &(_, leader)) in couplings.order.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let node = &scene.nodes[leader];
        let joint = node.joint.as_ref().expect("mapped leader joint");
        if joint.mimic.is_none() && couplings.values[leader].is_nan() {
            couplings.values[leader] =
                sampled_displacement(scene, pose, leader, node, joint, units, cancellation)?;
        }
    }
    couplings.propagate(scene, cancellation)?;
    pose.joint_locals.try_reserve_exact(couplings.order.len())?;
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(cancellation, index)?;
        if let Some(joint) = node.joint.as_ref().filter(|joint| joint.mimic.is_some()) {
            let value = couplings.values[index];
            pose.locals[index] = node.transform;
            if value != 0.0 {
                let local = joint_local(scene, node, joint, value, units, cancellation)?;
                apply_joint_local(pose, index, local)?;
            }
        }
    }
    Ok(())
}

fn sampled_displacement(
    scene: &Scene,
    pose: &ScenePose,
    index: usize,
    node: &Node,
    joint: &KinematicJoint,
    units: f64,
    cancellation: Option<&CancellationToken>,
) -> Result<f64, EvalError> {
    let local = pose.locals[index];
    if local == node.transform {
        return Ok(0.0);
    }
    match joint.kind {
        KinematicJointKind::Prismatic => {
            let sampled = pose
                .exact_local(index, node)
                .unwrap_or_else(|| local.into());
            let rest = node.local_transform_f64().to_matrix_f64()[3];
            let translation = sampled.to_matrix_f64()[3];
            let (axis, meters_per_axis_unit) =
                prismatic_axis(scene, node, joint.axis, units, cancellation)?;
            let delta: [f64; 3] = std::array::from_fn(|i| translation[i] - rest[i]);
            let distance = delta
                .into_iter()
                .zip(unit(axis))
                .map(|(a, b)| a * b)
                .sum::<f64>();
            Ok(distance / length(axis) * meters_per_axis_unit)
        }
        KinematicJointKind::Revolute | KinematicJointKind::Continuous => {
            let (
                AuthoredTransform::Trs { rotation: rest, .. },
                AuthoredTransform::Trs {
                    rotation: sample, ..
                },
            ) = (node.transform, local)
            else {
                return Ok(0.0);
            };
            if rest == sample {
                return Ok(0.0);
            }
            let inverse = rest
                .inverse()
                .ok_or(EvalError::InvalidData("invalid joint rest rotation"))?;
            let [x, y, z, w] = (inverse * sample).to_array().map(f64::from);
            let signed = [x, y, z]
                .into_iter()
                .zip(unit(joint.axis))
                .map(|(a, b)| a * b)
                .sum::<f64>();
            // Quaternion samples encode orientation modulo a full turn. Take
            // the principal twist about the joint axis in its authored frame.
            let signed = if w < 0.0 { -signed } else { signed };
            Ok(2.0 * signed.atan2(w.abs()))
        }
        _ => Ok(0.0),
    }
}

pub(crate) fn validate_joint_scene(
    scene: &Scene,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    if let Some(token) = cancellation {
        scene.validate_with_cancellation(token)?;
    } else {
        scene.validate()?;
    }
    Ok(())
}

// The caller validates the scene once, so a sweep can reuse the pose across samples.
pub(crate) fn evaluate_joint_pose_into(
    scene: &Scene,
    joint_count: usize,
    joint_value: impl Fn(&str) -> Option<f64>,
    meters_per_unit: f64,
    pose: &mut ScenePose,
    couplings: &mut JointCouplings,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    pose.reset_inputs(scene, cancellation)?;
    if joint_count != 0 || !couplings.order.is_empty() {
        couplings.resolve(scene, &joint_value, cancellation)?;
        pose.joint_locals.try_reserve_exact(
            joint_count
                .saturating_add(couplings.order.len())
                .min(scene.nodes.len()),
        )?;
        let mut matched = 0;
        for (index, node) in scene.nodes.iter().enumerate() {
            checkpoint(cancellation, index)?;
            if let Some(joint) = &node.joint {
                let provided = joint_value(&joint.name);
                matched += usize::from(provided.is_some());
                let q = couplings
                    .values
                    .get(index)
                    .copied()
                    .or(provided)
                    .unwrap_or(0.0);
                if !q.is_finite() {
                    return Err(EvalError::NonFinite("joint value"));
                }
                if q != 0.0 {
                    let columns =
                        joint_local(scene, node, joint, q, meters_per_unit, cancellation)?;
                    apply_joint_local(pose, index, columns)?;
                }
            }
        }
        check_cancelled(cancellation)?;
        if matched != joint_count {
            return Err(EvalError::InvalidData("unknown joint name"));
        }
    }
    pose.update_worlds(scene, cancellation)
}

fn apply_joint_local(
    pose: &mut ScenePose,
    index: usize,
    columns: [[f64; 4]; 4],
) -> Result<(), EvalError> {
    let local = Mat4::from_cols_array_2d(columns.map(|col| col.map(|v| v as f32)));
    if !local.is_finite() {
        return Err(EvalError::NonFinite("joint local transform"));
    }
    pose.locals[index] = AuthoredTransform::Matrix(local);
    pose.joint_locals.push((index, columns));
    Ok(())
}

fn joint_local(
    scene: &Scene,
    node: &Node,
    joint: &KinematicJoint,
    q: f64,
    meters_per_unit: f64,
    cancellation: Option<&CancellationToken>,
) -> Result<[[f64; 4]; 4], EvalError> {
    let rest = node.local_transform_f64().to_matrix_f64();
    let mut columns = rest;
    match joint.kind {
        KinematicJointKind::Revolute | KinematicJointKind::Continuous => {
            let [x, y, z] = unit(joint.axis);
            let (sin, cos) = q.sin_cos();
            let one_minus_cos = 1.0 - cos;
            let rotation = [
                [
                    cos + x * x * one_minus_cos,
                    y * x * one_minus_cos + z * sin,
                    z * x * one_minus_cos - y * sin,
                ],
                [
                    x * y * one_minus_cos - z * sin,
                    cos + y * y * one_minus_cos,
                    z * y * one_minus_cos + x * sin,
                ],
                [
                    x * z * one_minus_cos + y * sin,
                    y * z * one_minus_cos - x * sin,
                    cos + z * z * one_minus_cos,
                ],
            ];
            for (column, direction) in columns.iter_mut().zip(rotation) {
                let [x, y, z] = transform_vector(&rest, direction);
                *column = [x, y, z, 0.0];
            }
        }
        KinematicJointKind::Prismatic => {
            let (direction, meters_per_axis_unit) =
                prismatic_axis(scene, node, joint.axis, meters_per_unit, cancellation)?;
            let q = q / meters_per_axis_unit;
            for (coordinate, axis) in columns[3].iter_mut().zip(direction) {
                *coordinate = axis.mul_add(q, *coordinate);
            }
        }
        KinematicJointKind::Fixed => {
            return Err(EvalError::InvalidData("cannot move a fixed joint"));
        }
        _ => return Err(EvalError::Unsupported("kinematic joint kind")),
    }
    Ok(columns)
}

// Returns the translation direction in parent coordinates and its length in world meters.
// Callers validate the hierarchy and joint axis before using this conversion.
pub(crate) fn prismatic_axis(
    scene: &Scene,
    node: &Node,
    axis: [f64; 3],
    meters_per_unit: f64,
    cancellation: Option<&CancellationToken>,
) -> Result<([f64; 3], f64), EvalError> {
    let local_direction = transform_vector(&node.local_transform_f64().to_matrix_f64(), unit(axis));
    let mut world_direction = local_direction;
    let mut parent = node.parent;
    let mut depth = 0;
    while let Some(id) = parent {
        checkpoint(cancellation, depth)?;
        let ancestor = &scene[id];
        world_direction = transform_vector(
            &ancestor.local_transform_f64().to_matrix_f64(),
            world_direction,
        );
        parent = ancestor.parent;
        depth += 1;
    }
    let meters_per_axis_unit = length(world_direction) * meters_per_unit;
    if !meters_per_axis_unit.is_finite() {
        return Err(EvalError::NonFinite("prismatic axis meter scale"));
    }
    if meters_per_axis_unit <= 0.0 {
        return Err(EvalError::InvalidData(
            "prismatic axis has zero world meter scale",
        ));
    }
    Ok((local_direction, meters_per_axis_unit))
}

fn unit(axis: [f64; 3]) -> [f64; 3] {
    let norm = length(axis);
    axis.map(|component| component / norm)
}

fn transform_vector(columns: &[[f64; 4]; 4], [x, y, z]: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| columns[0][i] * x + columns[1][i] * y + columns[2][i] * z)
}

fn length([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}
