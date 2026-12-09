use std::collections::HashMap;

use baozi_core::{
    CancellationToken, JointActuatorMode, JointMimic, KinematicJoint, RigidBodyKind,
    RigidBodyPhysics, Scene,
};

use crate::{EvalError, check_cancelled, checkpoint};

use super::{AuditReport, AuditSeverity};

const MIMIC_REST_TOLERANCE: f64 = 1e-6;
// Match the USD exporter's tolerances for the normalized symmetric tensor.
const JACOBI_TOLERANCE: f64 = 1e-15;
const INERTIA_TRIANGLE_TOLERANCE: f64 = 1e-10;

pub(super) fn audit(
    scene: &Scene,
    report: &mut AuditReport,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    check_cancelled(cancellation)?;
    let mut joints = HashMap::new();
    let mut has_mimic = false;
    for (index, node) in scene.nodes.iter().enumerate() {
        checkpoint(cancellation, index)?;
        if !node.is_site
            && let Some(body) = &node.rigid_body
            && body.kind == RigidBodyKind::Dynamic
            && let Some(problem) = inertia_problem(body)
        {
            let name = node.name.as_deref().unwrap_or("unnamed");
            report.push_finding(
                AuditSeverity::Error,
                "physics.invalid_inertia",
                format!("Dynamic rigid body on node {index} ({name:?}) has {problem}."),
                None,
                Some(
                    "Author a finite, positive mass and a physically valid inertia tensor.".into(),
                ),
            );
        }
        if let Some(joint) = &node.joint {
            joints.try_reserve(1)?;
            // A partially auditable scene can contain duplicate names. Keep the first joint.
            joints.entry(joint.name.as_str()).or_insert(joint);
            has_mimic |= joint.mimic.is_some();
        }
    }
    if has_mimic {
        for (index, node) in scene.nodes.iter().enumerate() {
            checkpoint(cancellation, index)?;
            if let Some(joint) = &node.joint
                && let Some(mimic) = &joint.mimic
            {
                audit_mimic(
                    joint,
                    mimic,
                    joints.get(mimic.joint.as_str()).copied(),
                    report,
                );
            }
        }
    }
    check_cancelled(cancellation)
}

fn audit_mimic(
    joint: &KinematicJoint,
    mimic: &JointMimic,
    leader: Option<&KinematicJoint>,
    report: &mut AuditReport,
) {
    if let Some(leader) = leader {
        let residual = mimic.displacement_offset(leader, joint);
        if residual.abs() > MIMIC_REST_TOLERANCE {
            report.push_finding(
                AuditSeverity::Warning,
                "physics.mimic_rest_pose_mismatch",
                format!(
                    "The qpos0 rest pose of mimic follower {:?} violates coupling with {:?} by {residual} and can snap at frame 0 in MuJoCo or Isaac (leader qpos0 = {}, follower qpos0 = {}).",
                    joint.name,
                    leader.name,
                    leader.qpos0.unwrap_or(0.0),
                    joint.qpos0.unwrap_or(0.0),
                ),
                residual.is_finite().then_some(residual),
                Some("Align the follower's qpos0 with the coupled leader rest coordinate.".into()),
            );
        }
    }

    let mode = joint
        .actuator
        .map_or(JointActuatorMode::Passive, |actuator| actuator.mode);
    let stiffness = joint.stiffness.unwrap_or(0.0);
    if mode != JointActuatorMode::Passive || stiffness > 0.0 {
        report.push_finding(
            AuditSeverity::Warning,
            "physics.mimic_follower_actuator",
            format!(
                "Mimic follower {:?} has actuator mode {mode:?} and joint stiffness {stiffness}. Active drives can conflict with coupling to {:?} in physics solvers.",
                joint.name, mimic.joint,
            ),
            None,
            Some("Use a passive actuator mode and zero joint stiffness on the follower.".into()),
        );
    }
}

fn inertia_problem(body: &RigidBodyPhysics) -> Option<&'static str> {
    // A massless virtual body uses generated mass properties in the USD exporter.
    let synthetic_mass = body.virtual_inertia && body.mass_kg == 0.0;
    if !synthetic_mass && (!body.mass_kg.is_finite() || body.mass_kg <= 0.0) {
        return Some("a nonfinite or nonpositive mass");
    }

    let inertia = body.inertia_tensor;
    if synthetic_mass && inertia == [0.0; 6] {
        return None;
    }
    let scale = inertia.into_iter().map(f64::abs).fold(0.0, f64::max);
    let invalid_moments = "nonfinite or nonpositive principal moments";
    if scale == 0.0 || !inertia.into_iter().all(f64::is_finite) {
        return Some(invalid_moments);
    }
    let [xx, yy, zz, xy, xz, yz] = inertia.map(|value| value / scale);
    let trace = xx + yy + zz;
    let tensor = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
    let Some(moments) = principal_moments(tensor) else {
        return Some("a tensor whose principal moments did not converge");
    };
    if moments
        .into_iter()
        .map(|moment| moment * scale)
        .any(|moment| !moment.is_finite() || moment <= 0.0)
    {
        return Some(invalid_moments);
    }
    let [smallest, middle, largest] = moments;
    if largest - (middle + smallest) > INERTIA_TRIANGLE_TOLERANCE * trace {
        return Some("principal moments that violate the inertia triangle inequality");
    }
    None
}

fn principal_moments(mut tensor: [[f64; 3]; 3]) -> Option<[f64; 3]> {
    let off_diagonal = |tensor: &[[f64; 3]; 3]| {
        tensor[0][1]
            .abs()
            .max(tensor[0][2].abs())
            .max(tensor[1][2].abs())
    };
    for _ in 0..32 {
        for (left, right, remaining) in [(0, 1, 2), (0, 2, 1), (1, 2, 0)] {
            let coupling = tensor[left][right];
            if coupling == 0.0 {
                continue;
            }
            let delta = (tensor[right][right] - tensor[left][left]) * 0.5;
            let tangent = coupling * delta.signum() / (delta.abs() + delta.hypot(coupling));
            let cosine = (1.0 + tangent * tangent).sqrt().recip();
            let sine = tangent * cosine;
            let (other_left, other_right) = (tensor[left][remaining], tensor[right][remaining]);
            tensor[left][left] -= tangent * coupling;
            tensor[right][right] += tangent * coupling;
            tensor[left][right] = 0.0;
            tensor[right][left] = 0.0;
            tensor[left][remaining] = cosine * other_left - sine * other_right;
            tensor[right][remaining] = sine * other_left + cosine * other_right;
            tensor[remaining][left] = tensor[left][remaining];
            tensor[remaining][right] = tensor[right][remaining];
        }
        // Scale the stopping criterion to the smallest moment as well. A tiny
        // coupling can still dominate two small moments of an anisotropic tensor.
        let smallest = (0..3)
            .map(|i| tensor[i][i].abs())
            .fold(f64::INFINITY, f64::min);
        if off_diagonal(&tensor) <= JACOBI_TOLERANCE * smallest {
            break;
        }
    }
    if off_diagonal(&tensor) > JACOBI_TOLERANCE {
        return None;
    }
    let mut moments = [tensor[0][0], tensor[1][1], tensor[2][2]];
    moments.sort_unstable_by(f64::total_cmp);
    Some(moments)
}
