use std::collections::BTreeMap;

use baozi_core::{
    AuthoredTransform, CancellationToken, KinematicJoint, KinematicJointKind, Mat4, Scene,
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
        joint_values,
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
    joint_values: &BTreeMap<&str, f64>,
    meters_per_unit: f64,
    pose: &mut ScenePose,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    pose.reset_inputs(scene, cancellation)?;
    if !joint_values.is_empty() {
        pose.joint_locals
            .try_reserve_exact(joint_values.len().min(scene.nodes.len()))?;
        let mut matched = 0;
        for (index, node) in scene.nodes.iter().enumerate() {
            checkpoint(cancellation, index)?;
            if let Some(joint) = &node.joint
                && let Some(&q) = joint_values.get(joint.name.as_str())
            {
                matched += 1;
                if !q.is_finite() {
                    return Err(EvalError::NonFinite("joint value"));
                }
                if q != 0.0 {
                    let q = if joint.kind == KinematicJointKind::Prismatic {
                        q / meters_per_unit
                    } else {
                        q
                    };
                    let columns = joint_local(node.transform.to_matrix(), joint, q)?;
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
        if matched != joint_values.len() {
            return Err(EvalError::InvalidData("unknown joint name"));
        }
    }
    pose.update_worlds(scene, cancellation)
}

fn joint_local(rest: Mat4, joint: &KinematicJoint, q: f64) -> Result<[[f64; 4]; 4], EvalError> {
    let mut columns = rest.columns.map(|col| col.map(f64::from));
    match joint.kind {
        KinematicJointKind::Revolute | KinematicJointKind::Continuous => {
            let [x, y, z] = joint.axis;
            let norm = x.hypot(y).hypot(z);
            let [x, y, z] = joint.axis.map(|v| v / norm);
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
                let [x, y, z] = rest.transform_vector3_f64(direction);
                *column = [x, y, z, 0.0];
            }
        }
        KinematicJointKind::Prismatic => {
            let direction = rest.transform_vector3_f64(joint.axis);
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
