//! Read-only scene delivery checks for geometry, bounds, images, physics, and target conventions.

use baozi_core::{CancellationToken, Scene};

use crate::quality::analyze_scene_quality_with_cancellation;
use crate::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose, check_cancelled};

mod bounds;
mod config;
pub(crate) mod contact;
mod geometry;
mod images;
mod kinematic_sweep;
mod physics;
mod report;
mod surface;

pub use crate::pose::evaluate_joint_pose;
pub use config::{AuditConfig, AuditSourceFormat, AuditTarget};
pub use contact::{
    ColliderProxySealsCavity, ContactAnalysis, ContactAuditConfig, ContactAuditReport, ContactBody,
    ContactClassification, ContactDiagnostics, ContactMatingExemption, ContactPairReport,
    ContactStatusCounts, ContactTriangleRef, ContactUnknownReason, analyze_pose_contacts,
    analyze_scene_contacts,
};
pub use images::ImageAuditInput;
pub use kinematic_sweep::{
    KinematicSweepCollision, KinematicSweepConfig, KinematicSweepReport, SweepCoverage,
    analyze_kinematic_sweep,
};
pub use report::{
    AuditFinding, AuditMetrics, AuditReport, AuditSeverity, AuditSubject, ImageAuditEntry,
};

const QUALITY_HINT: &str = "baozi convert <in> <out> --preset quality";

/// Audits the authored scene and measures its base-pose bounds in meters.
///
/// Image metadata is supplied in scene image order. Images without an input row use
/// the metadata available in the scene payload. External images are never opened.
/// A scene that fails [`Scene::validate`] yields a `scene.invalid` finding. The audit also
/// reports counts and checks that can be gathered safely, including authored physics checks.
///
/// # Errors
///
/// Returns [`EvalError::Cancelled`] if the audit observes cancellation. A valid scene
/// can return an evaluation error if its placements or measurements cannot be represented.
pub fn audit_scene(
    scene: &Scene,
    config: &AuditConfig,
    image_inputs: Option<&[ImageAuditInput]>,
    cancellation: Option<&CancellationToken>,
) -> Result<AuditReport, EvalError> {
    audit(scene, None, config, image_inputs, None, cancellation)
}

/// Audits a scene using the deformed bounds at the supplied sample.
///
/// Use a pose sampled from this scene. The audit uses sampled transforms, morphs, and
/// skinning for bounds. Topology measurements use the authored base-pose placements.
/// Physics checks use the authored mass properties and joint reference coordinates.
/// Image metadata and invalid-scene reporting follow [`audit_scene`].
///
/// # Errors
///
/// Returns the evaluation and cancellation errors described by [`audit_scene`], as well
/// as pose errors when the sampled bounds cannot be evaluated.
pub fn audit_scene_at_pose(
    scene: &Scene,
    pose: &ScenePose,
    config: &AuditConfig,
    image_inputs: Option<&[ImageAuditInput]>,
    cancellation: Option<&CancellationToken>,
) -> Result<AuditReport, EvalError> {
    audit(scene, Some(pose), config, image_inputs, None, cancellation)
}

/// Audits the scene using a previously computed contact report for contact findings.
///
/// Pass a report computed for this scene at the same pose and with the same contact thresholds.
/// A `None` pose uses authored rest geometry. Contact findings are enabled by `config.contacts`,
/// just as in [`audit_scene`] and [`audit_scene_at_pose`]. The result owns a copy of the report.
///
/// # Errors
///
/// Returns evaluation and cancellation errors as described in [`audit_scene_at_pose`].
pub fn audit_scene_with_contact_report(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &AuditConfig,
    image_inputs: Option<&[ImageAuditInput]>,
    contacts: &ContactAuditReport,
    cancellation: Option<&CancellationToken>,
) -> Result<AuditReport, EvalError> {
    audit(
        scene,
        pose,
        config,
        image_inputs,
        Some(contacts),
        cancellation,
    )
}

fn audit(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &AuditConfig,
    image_inputs: Option<&[ImageAuditInput]>,
    contacts: Option<&ContactAuditReport>,
    cancellation: Option<&CancellationToken>,
) -> Result<AuditReport, EvalError> {
    // Quality analysis runs Scene::validate before traversing the scene.
    let quality = analyze_scene_quality_with_cancellation(scene, cancellation);
    check_cancelled(cancellation)?;
    let mut report = AuditReport {
        target: config.target,
        metrics: AuditMetrics {
            mesh_count: scene.meshes.len(),
            instance_count: scene.mesh_instances.len(),
            material_count: scene.materials.len(),
            image_count: scene.images.len(),
            unit_scale_to_meters: scene
                .space
                .unit_scale_to_meters
                .filter(|scale| scale.is_finite() && *scale > 0.0)
                .unwrap_or(1.0),
            ..AuditMetrics::default()
        },
        images: Vec::new(),
        findings: Vec::new(),
        contacts: None,
    };
    match quality {
        Ok(quality) => {
            surface::record(quality, &mut report);
            let extrema = match pose {
                Some(pose) => {
                    if !scene.mesh_instances.is_empty() {
                        pose.check_scene_match(scene)?;
                    }
                    SceneEvaluator::new().compute_animated_bounds_f64_with_scratch(
                        scene,
                        pose,
                        &mut EvaluatedPrimitive::default(),
                    )?
                }
                None => scene.compute_bounds_f64(),
            };
            check_cancelled(cancellation)?;
            bounds::audit(extrema, scene.space, config, &mut report)?;
            if config.contacts.enabled {
                contact::mass::audit(scene, pose, &config.contacts, &mut report, cancellation)?;
                let contacts = if let Some(contacts) = contacts {
                    contacts.clone()
                } else if let Some(pose) = pose {
                    analyze_pose_contacts(scene, pose, &config.contacts, cancellation)?.report
                } else {
                    analyze_scene_contacts(scene, &config.contacts, cancellation)?.report
                };
                contact::findings(scene, &mut report, contacts, &config.contacts);
            }
        }
        Err(EvalError::Validation(error)) => {
            report.push_finding(
                AuditSeverity::Error,
                "scene.invalid",
                format!("Scene validation failed with {error}"),
                None,
                None,
            );
        }
        Err(error) => return Err(error),
    }
    physics::audit(scene, &mut report, cancellation)?;
    geometry::audit(scene, config.source_format, &mut report, cancellation)?;
    images::audit(scene, config, image_inputs, &mut report, cancellation)?;
    bounds::audit_conventions(scene.space, &mut report);
    check_cancelled(cancellation)?;
    Ok(report)
}

fn target_hint(target: AuditTarget) -> String {
    format!("baozi convert <in> <out> --target {}", target.as_str())
}
