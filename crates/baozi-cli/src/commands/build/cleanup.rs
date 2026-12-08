use std::io;

use baozi::Severity;
use baozi::eval::audit::AuditSeverity;
use baozi::model::{ExternalCleanupDiagnostic, ExternalCleanupReport, ExternalCleanupSeverity};
use baozi::session::cleanup_omission_severity;
use serde_json::{Value, json};

use crate::commands::lint::Finding;
use crate::output::{OutputContext, diagnostic_json};

use super::BuildFindings;

pub(super) fn findings(
    reports: &[ExternalCleanupReport],
    diagnostics: &mut Vec<Value>,
    output: &mut OutputContext,
) -> io::Result<BuildFindings> {
    let mut findings = BuildFindings::default();
    for report in reports {
        for step in &report.steps {
            let omitted = cleanup_omission_severity(step).map(|severity| {
                findings.truncated = true;
                ExternalCleanupDiagnostic {
                    code: "session.cleanup_diagnostic_omitted".into(),
                    severity,
                    message: format!("Omitted {} diagnostics", step.dropped_diagnostics),
                    source_mesh: None,
                    source_primitive: None,
                }
            });
            for diagnostic in step.diagnostics.iter().chain(omitted.as_ref()) {
                let (severity, audit_severity) = match diagnostic.severity {
                    ExternalCleanupSeverity::Info => (Severity::Info, AuditSeverity::Info),
                    ExternalCleanupSeverity::Warning => (Severity::Warning, AuditSeverity::Warning),
                    ExternalCleanupSeverity::Error => (Severity::Error, AuditSeverity::Error),
                };
                let message = format!(
                    "{} ({} at step {} of {} for {})",
                    diagnostic.message,
                    step.step_name,
                    step.step_index,
                    report.def_name,
                    report.logical_ref,
                );
                output.diagnostic(
                    "cleanup",
                    severity,
                    format_args!(
                        "{}[{}]: {message}",
                        audit_severity.as_str(),
                        diagnostic.code
                    ),
                )?;
                let mut entry = diagnostic_json(severity, &diagnostic.code, &message, None);
                entry["logical_ref"] = json!(report.logical_ref);
                entry["node"] = json!(report.def_name);
                entry["step_index"] = json!(step.step_index);
                entry["source_mesh"] = json!(diagnostic.source_mesh);
                entry["source_primitive"] = json!(diagnostic.source_primitive);
                diagnostics.push(entry);
                findings.entries.push(Finding {
                    severity: audit_severity,
                    code: diagnostic.code.clone().into(),
                    message,
                    metric: None,
                    hint: None,
                    suggested_render_args: None,
                });
            }
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use baozi::model::{ExternalCleanupStepReport, ExternalCleanupStepStatus};

    use crate::cli::{ColorChoice, FailOn};

    use super::*;

    #[test]
    fn omitted_diagnostics_preserve_the_reported_severity() {
        let mut report = ExternalCleanupReport {
            logical_ref: "scan.glb".into(),
            def_name: "cleaned".into(),
            steps: vec![ExternalCleanupStepReport {
                step_index: 0,
                step_name: "weld_vertices".into(),
                status: ExternalCleanupStepStatus::Applied,
                triangles_before: 2,
                triangles_after: 2,
                vertices_before: 6,
                vertices_after: 4,
                diagnostics: Vec::new(),
                dropped_diagnostics: 3,
                max_dropped_severity: Some(ExternalCleanupSeverity::Info),
            }],
            ..ExternalCleanupReport::default()
        };
        let mut output = OutputContext::new(ColorChoice::Never, true, true);
        for (highest, expected) in [
            (Some(ExternalCleanupSeverity::Info), AuditSeverity::Info),
            (
                Some(ExternalCleanupSeverity::Warning),
                AuditSeverity::Warning,
            ),
            (Some(ExternalCleanupSeverity::Error), AuditSeverity::Error),
            (None, AuditSeverity::Warning),
        ] {
            report.steps[0].max_dropped_severity = highest;
            let mut diagnostics = Vec::new();
            let findings =
                findings(std::slice::from_ref(&report), &mut diagnostics, &mut output).unwrap();
            assert!(findings.truncated);
            assert_eq!(findings.entries.len(), 1);
            assert_eq!(findings.entries[0].severity, expected);
            assert_eq!(
                FailOn::Warning.reached(findings.entries[0].severity),
                expected != AuditSeverity::Info
            );
            assert_eq!(diagnostics[0]["code"], "session.cleanup_diagnostic_omitted");
            assert_eq!(diagnostics[0]["severity"], expected.as_str());
        }
    }
}
