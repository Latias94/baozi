use baozi::eval::audit::{
    AuditSeverity, ContactAuditConfig, KinematicSweepConfig, KinematicSweepReport,
    analyze_kinematic_sweep,
};
use baozi::{CancellationToken, EvalError, Scene};

use crate::cli::SweepArgs;

use super::lint::Finding;

pub(super) fn run(
    args: &SweepArgs,
    scene: &Scene,
    contacts: &ContactAuditConfig,
    cancellation: &CancellationToken,
    findings: &mut Vec<Finding>,
) -> Result<Option<KinematicSweepReport>, EvalError> {
    if !args.kinematic_sweep {
        return Ok(None);
    }
    let mut config = KinematicSweepConfig {
        contacts: contacts.clone(),
        exempt_direct_joint_neighbors: args.exempt_direct_joint_neighbors,
        ..KinematicSweepConfig::default()
    };
    if let Some(samples) = args.sweep_samples {
        config.samples_per_joint = usize::from(samples);
    }
    let report = analyze_kinematic_sweep(scene, &config, Some(cancellation))?;
    if !report.passed {
        let (code, message) = match &report.incomplete_reason {
            Some(reason) => ("kinematic_sweep.incomplete", reason.clone()),
            None => (
                "kinematic_sweep.intersecting",
                "Kinematic sweep found a non-exempt intersection".into(),
            ),
        };
        findings.push(Finding {
            severity: AuditSeverity::Error,
            code: code.into(),
            message,
            metric: None,
            hint: None,
        });
    }
    Ok(Some(report))
}

pub(super) fn summary(report: &KinematicSweepReport) -> String {
    let status = if report.incomplete {
        "incomplete"
    } else if report.passed {
        "passed"
    } else {
        "failed"
    };
    format!(
        "Kinematic sweep {status} ({} sampled poses, {} observed intersections)",
        report.pose_evaluations,
        report.collisions.len(),
    )
}
