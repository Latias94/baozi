use crate::{ExportDiagnostic, ExportFormatInfo};

/// Format, diagnostics, and companion resources from a successful export.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExportReport {
    /// The encoder selected for the output.
    pub format: ExportFormatInfo,
    /// Unique diagnostics in encounter order, up to the configured limit.
    pub diagnostics: Vec<ExportDiagnostic>,
    /// Names of the resources written alongside the primary asset, in staging order.
    pub written_sidecars: Vec<String>,
    pub(crate) loss_occurred: bool,
    pub(crate) diagnostics_truncated: bool,
}

impl ExportReport {
    /// Returns whether the encoder reported any representation loss, regardless of the diagnostic limit.
    pub fn loss_occurred(&self) -> bool {
        self.loss_occurred
    }

    /// Returns whether the diagnostic limit omitted any distinct diagnostic.
    pub fn diagnostics_truncated(&self) -> bool {
        self.diagnostics_truncated
    }

    /// Returns whether the encoder reported losses or the report contains loss diagnostics.
    pub fn has_losses(&self) -> bool {
        self.loss_occurred()
            || self
                .diagnostics
                .iter()
                .any(|diagnostic| !diagnostic.informational)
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
            loss_occurred: false,
            diagnostics_truncated: false,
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
