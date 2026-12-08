use std::collections::BTreeSet;

use baozi::eval::audit::{
    AuditSeverity, ContactAuditConfig, KinematicSweepConfig, KinematicSweepReport,
    analyze_kinematic_sweep,
};
use baozi::scene::KinematicJointKind;
use baozi::{CancellationToken, EvalError, Scene};

use crate::cli::SweepArgs;

use super::{contact::body_label, lint::Finding};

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
        let axes = scene
            .nodes
            .iter()
            .filter(|node| {
                node.joint.as_ref().is_some_and(|joint| {
                    joint.kind != KinematicJointKind::Fixed && joint.mimic.is_none()
                })
            })
            .count();
        if axes >= 3 {
            config.max_pose_evaluations = config
                .samples_per_joint
                .saturating_mul(axes)
                .max(axes.saturating_mul(3).saturating_add(1))
                .min(1024);
        }
    }
    let report = analyze_kinematic_sweep(scene, &config, Some(cancellation))?;
    if let Some(warning) = report.no_joints_warning() {
        findings.push(Finding {
            severity: warning.severity,
            code: warning.code.into(),
            message: warning.message,
            metric: warning.metric,
            hint: warning.hint,
            suggested_render_args: None,
        });
    }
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
            hint: intersection_details(&report, args.exempt_direct_joint_neighbors),
            suggested_render_args: None,
        });
    }
    Ok(Some(report))
}

fn intersection_details(report: &KinematicSweepReport, exempt_neighbors: bool) -> Option<String> {
    let mut seen = BTreeSet::new();
    let details = report
        .collisions
        .iter()
        .filter(|pair| !(exempt_neighbors && pair.is_direct_joint_neighbor))
        .filter(|pair| seen.insert((pair.body_a, pair.body_b, pair.node_a, pair.node_b)))
        .map(|pair| {
            let a = body_label(pair.body_a, pair.label_a.as_deref());
            let b = body_label(pair.body_b, pair.label_b.as_deref());
            format!("{a} intersects {b} at {}", pair.pose_label)
        })
        .collect::<Vec<_>>()
        .join("\n  ");
    (!details.is_empty()).then_some(details)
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
        "Kinematic sweep {status} ({} sampled poses, {} observed intersections, {} filtered pairs)",
        report.pose_evaluations,
        report.collisions.len(),
        report.filtered_pairs,
    )
}
