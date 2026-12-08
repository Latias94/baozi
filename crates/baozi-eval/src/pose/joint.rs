use std::collections::BTreeMap;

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
/// the requested values. Authored visibility, morph weights, and skin bindings are retained.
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
        cancellation,
    )?;
    Ok(pose)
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
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    pose.reset_inputs(scene, cancellation)?;
    if joint_count != 0 {
        pose.joint_locals
            .try_reserve_exact(joint_count.min(scene.nodes.len()))?;
        let mut matched = 0;
        for (index, node) in scene.nodes.iter().enumerate() {
            checkpoint(cancellation, index)?;
            if let Some(joint) = &node.joint
                && let Some(q) = joint_value(&joint.name)
            {
                matched += 1;
                if !q.is_finite() {
                    return Err(EvalError::NonFinite("joint value"));
                }
                if q != 0.0 {
                    let columns =
                        joint_local(scene, node, joint, q, meters_per_unit, cancellation)?;
                    let local = Mat4::from_cols_array_2d(columns.map(|col| col.map(|v| v as f32)));
                    if !local.is_finite() {
                        return Err(EvalError::NonFinite("joint local transform"));
                    }
                    pose.locals[index] = AuthoredTransform::Matrix(local);
                    pose.joint_locals.push((index, columns));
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
