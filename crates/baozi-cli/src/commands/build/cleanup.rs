use std::io;

use baozi::Severity;
use baozi::eval::audit::AuditSeverity;
use baozi::model::{ExternalCleanupDiagnostic, ExternalCleanupReport, ExternalCleanupSeverity};
use serde_json::{Value, json};

use crate::commands::lint::Finding;
use crate::output::{OutputContext, diagnostic_json};

pub(super) fn findings(
    reports: &[ExternalCleanupReport],
    diagnostics: &mut Vec<Value>,
    output: &mut OutputContext,
) -> io::Result<Vec<Finding>> {
    let mut findings = Vec::new();
    for report in reports {
        for step in &report.steps {
            let omitted = (step.dropped_diagnostics > 0).then(|| ExternalCleanupDiagnostic {
                code: "session.cleanup_diagnostic_omitted".into(),
                severity: step
                    .max_dropped_severity
                    .unwrap_or(ExternalCleanupSeverity::Warning)
                    .max(ExternalCleanupSeverity::Warning),
                message: format!("Omitted {} diagnostics", step.dropped_diagnostics),
                source_mesh: None,
                source_primitive: None,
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
                findings.push(Finding {
                    severity: audit_severity,
                    code: diagnostic.code.clone().into(),
                    message,
                    metric: None,
                    hint: None,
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
    fn omitted_info_diagnostics_reach_the_warning_gate() {
        let report = ExternalCleanupReport {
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
        let mut diagnostics = Vec::new();
        let mut output = OutputContext::new(ColorChoice::Never, true, true);
        let findings = findings(&[report], &mut diagnostics, &mut output).unwrap();
        assert_eq!(findings.len(), 1);
        assert!(FailOn::Warning.reached(findings[0].severity));
        assert!(!FailOn::Error.reached(findings[0].severity));
        assert_eq!(diagnostics[0]["code"], "session.cleanup_diagnostic_omitted");
        assert_eq!(diagnostics[0]["severity"], "warning");
    }
}
