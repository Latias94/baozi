use baozi_core::KinematicJointKind;
use baozi_eval::audit::{KinematicSweepConfig, KinematicSweepReport, analyze_kinematic_sweep};
use baozi_model::ModelLedger;

use crate::error::eval_error;
use crate::{DiagnosticSubject, FindingSeverity, SessionError, VerifySpec};

use super::{Evaluation, PreparedScene};

impl Evaluation<'_, '_> {
    pub(crate) fn kinematic_sweep(
        &self,
        prepared: &mut PreparedScene,
        verify: &VerifySpec,
        summarize_spatial: bool,
    ) -> Result<Option<KinematicSweepReport>, SessionError> {
        self.control.check()?;
        let scene = &prepared.build.scene;
        if verify.kinematic_sweep.is_none()
            && !(summarize_spatial
                && scene.nodes.iter().any(|node| {
                    node.joint
                        .as_ref()
                        .is_some_and(|joint| joint.kind != KinematicJointKind::Fixed)
                }))
        {
            return Ok(None);
        }

        let mut config = KinematicSweepConfig {
            contacts: self.contact_config(prepared, &verify.contact_config),
            ..KinematicSweepConfig::default()
        };
        if let Some(spec) = &verify.kinematic_sweep {
            config.samples_per_joint = spec.samples_per_joint;
            config.check_pairs = spec.check_pairs;
            config.exempt_direct_joint_neighbors = spec.exempt_direct_joint_neighbors;
        }
        // Each pose owns a contact audit. Divide the session's work allowance across
        // the maximum number of admitted poses so a sweep cannot multiply that allowance.
        let work = ModelLedger::new(&self.budget.model).max_work_steps();
        config.contacts.max_triangle_checks = config
            .contacts
            .max_triangle_checks
            .min(work / config.max_pose_evaluations);
        let report = analyze_kinematic_sweep(scene, &config, Some(&self.control.cancellation))
            .map_err(eval_error)?;

        let findings = &mut prepared.build.findings;
        if verify.kinematic_sweep.is_some()
            && let Some(warning) = report.no_joints_warning()
        {
            findings.push(
                warning.code,
                FindingSeverity::Warning,
                DiagnosticSubject::Scene,
                warning.message.as_str(),
            );
        }
        if let Some(reason) = &report.incomplete_reason {
            findings.incomplete();
            findings.push(
                "kinematic_sweep.incomplete",
                FindingSeverity::Error,
                DiagnosticSubject::Scene,
                reason.as_str(),
            );
        }
        if let Some(message) = &report.intersection_message {
            findings.push(
                "kinematic_sweep.intersecting",
                FindingSeverity::Error,
                DiagnosticSubject::Scene,
                message.as_str(),
            );
        }
        Ok(Some(report))
    }
}
