use crate::{ExportDiagnostic, ExportFormatInfo};

/// Format, diagnostics, and companion resources from a successful export.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExportReport {
    /// The encoder selected for the output.
    pub format: ExportFormatInfo,
    /// Unique Lenient warnings in encounter order, up to the configured limit.
    pub diagnostics: Vec<ExportDiagnostic>,
    /// Names of the resources written alongside the primary asset, in staging order.
    pub written_sidecars: Vec<String>,
}

impl ExportReport {
    /// Returns whether the report contains any representation loss diagnostics.
    pub fn has_losses(&self) -> bool {
        !self.diagnostics.is_empty()
    }

    /// Returns whether the export reported no representation losses.
    pub fn is_lossless(&self) -> bool {
        !self.has_losses()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_representation_diagnostics_count_as_losses() {
        let mut report = ExportReport {
            format: ExportFormatInfo::new("test", "Test", &[]),
            diagnostics: Vec::new(),
            written_sidecars: vec!["companion.bin".into()],
        };
        assert!(!report.has_losses());
        assert!(report.is_lossless());

        report
            .diagnostics
            .push(ExportDiagnostic::new("loss", "dropped data"));
        assert!(report.has_losses());
        assert!(!report.is_lossless());
    }
}
