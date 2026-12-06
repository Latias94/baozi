use baozi_eval::audit::{
    ContactAuditConfig, ContactAuditReport, ContactBody, ContactClassification, ContactPairReport,
    analyze_pose_contacts, analyze_scene_contacts,
};

use crate::diagnostics::Findings;
use crate::error::eval_error;
use crate::{ContactEndpoint, DiagnosticSubject, FindingSeverity, SessionError};

use super::{ContactConfig, Evaluation, PreparedScene};

impl Evaluation<'_, '_> {
    pub(crate) fn contact_config(
        &self,
        prepared: &PreparedScene,
        settings: &ContactConfig,
    ) -> ContactAuditConfig {
        let mut config = ContactAuditConfig::from(settings);
        config.mating_exemptions.clone_from(&prepared.build.mating);
        // Authored mating data is supplied through the remapped declarations above.
        config.read_scene_metadata_exemptions = config.mating_exemptions.is_empty();
        config.max_memory_bytes = config
            .max_memory_bytes
            .min(self.budget.model.max_memory_bytes);
        config.max_triangle_checks = config
            .max_triangle_checks
            .min(baozi_model::ModelLedger::new(&self.budget.model).max_work_steps());
        config.max_bodies = config.max_bodies.min(self.budget.model.max_instances);
        config
    }

    pub(crate) fn contacts(
        &self,
        prepared: &mut PreparedScene,
        settings: &ContactConfig,
    ) -> Result<(), SessionError> {
        let config = self.contact_config(prepared, settings);
        let scene = &prepared.build.scene;
        let cancel = Some(&self.control.cancellation);
        let analysis = match prepared.pose.as_ref() {
            Some(pose) => analyze_pose_contacts(scene, pose, &config, cancel),
            None => analyze_scene_contacts(scene, &config, cancel),
        }
        .map_err(eval_error)?;
        record(&mut prepared.build.findings, &analysis.report, settings);
        prepared.contacts = Some(analysis);
        Ok(())
    }
}

fn record(findings: &mut Findings, report: &ContactAuditReport, config: &ContactConfig) {
    use ContactClassification::{Contact, Disjoint, Intersecting, NearGap, Unknown};
    let mut reported_pairs = 0;
    let mut reported_intersections = 0;
    let mut reported_unknown = 0;
    let mut reported_warn_gaps = 0;
    for pair in &report.pairs {
        let (code, severity) = match pair.classification {
            Disjoint => continue,
            Contact => ("contact.touching", FindingSeverity::Info),
            NearGap => {
                if config.warn_on_near_gap && !pair.exempted_mating {
                    reported_warn_gaps += 1;
                    ("contact.near_gap", FindingSeverity::Warning)
                } else {
                    ("contact.near_gap", FindingSeverity::Info)
                }
            }
            Intersecting => {
                reported_intersections += 1;
                ("contact.intersecting", FindingSeverity::Error)
            }
            Unknown => {
                reported_unknown += 1;
                let severity = if config.fail_on_unknown {
                    FindingSeverity::Error
                } else {
                    FindingSeverity::Warning
                };
                ("contact.unknown", severity)
            }
        };
        reported_pairs += 1;
        record_pair(findings, report, pair, code, severity);
    }
    let counts = report.status_counts;
    let all_relevant = counts.intersecting + counts.unknown + counts.near_gap + counts.contact;
    if reported_pairs < all_relevant {
        findings.incomplete();
        if counts.intersecting > reported_intersections {
            findings.gate(
                "contact.intersecting",
                format!("{} total body pairs intersect", counts.intersecting),
            );
        }
        if config.fail_on_unknown && counts.unknown > reported_unknown {
            findings.gate(
                "contact.unknown",
                format!("{} total body pairs remain unknown", counts.unknown),
            );
        }
        // Retained examples can omit a severity that is still present in the full counts.
        if !config.fail_on_unknown && counts.unknown > reported_unknown {
            findings.push(
                "contact.unknown_summary",
                FindingSeverity::Warning,
                DiagnosticSubject::Scene,
                format!("{} total body pairs remain unknown", counts.unknown),
            );
        }
        if config.warn_on_near_gap && report.non_exempted_near_gaps > reported_warn_gaps {
            findings.push(
                "contact.near_gap_summary",
                FindingSeverity::Warning,
                DiagnosticSubject::Scene,
                format!(
                    "{} total near-gap body pairs",
                    report.non_exempted_near_gaps
                ),
            );
        }
        findings.push(
            "contact.pairs_omitted",
            FindingSeverity::Info,
            DiagnosticSubject::Scene,
            format!(
                "{} detailed contact findings were omitted",
                all_relevant - reported_pairs
            ),
        );
    }
    if report.budget_incomplete
        || report.diagnostics.mating_budget_exceeded
        || report.unexamined_pairs > 0
    {
        findings.incomplete();
        findings.gate("contact.budget_incomplete", format!("Contact analysis exhausted a resource budget ({} unexamined pairs, mating budget exceeded: {})", report.unexamined_pairs, report.diagnostics.mating_budget_exceeded));
    }
}

fn record_pair(
    findings: &mut Findings,
    report: &ContactAuditReport,
    pair: &ContactPairReport,
    code: &str,
    severity: FindingSeverity,
) {
    let Some(a) = report.bodies.get(pair.body_a).map(endpoint) else {
        findings.incomplete();
        return;
    };
    let Some(b) = report.bodies.get(pair.body_b).map(endpoint) else {
        findings.incomplete();
        return;
    };
    let (a, b, witness_a, witness_b) = if a <= b {
        (a, b, pair.witness_a, pair.witness_b)
    } else {
        (b, a, pair.witness_b, pair.witness_a)
    };
    let message = match pair.unknown_reason {
        Some(reason) => format!("{:?} ({reason:?})", pair.classification),
        None if pair.exempted_mating => format!(
            "{:?} within a declared mating exemption",
            pair.classification
        ),
        None => format!("{:?}", pair.classification),
    };
    let finding = findings.push(code, severity, DiagnosticSubject::Contact { a, b }, message);
    finding.metric = pair
        .min_surface_distance_m
        .or(pair.containment_clearance_m)
        .filter(|value| value.is_finite());
    finding.witness_a = witness_a.filter(|point| point.iter().all(|axis| axis.is_finite()));
    finding.witness_b = witness_b.filter(|point| point.iter().all(|axis| axis.is_finite()));
}

fn endpoint(body: &ContactBody) -> ContactEndpoint {
    ContactEndpoint {
        node_path_or_id: body
            .node
            .map_or_else(|| format!("mesh:{}", body.mesh), |id| format!("node:{id}")),
        instance_id: body.instance.map(|id| id.0),
        placement_index: body.placement_index,
    }
}
