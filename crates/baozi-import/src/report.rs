use baozi_core::Scene;

use crate::{AssetObservation, AssetPath, Diagnostic, FormatInfo, ObservedAsset, Severity};

/// A validated scene and the information collected during its import.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ImportReport {
    /// The imported scene.
    pub scene: Scene,
    /// The format plugin that imported the asset.
    pub format: FormatInfo,
    /// Diagnostics emitted during import.
    pub diagnostics: Vec<Diagnostic>,
    /// Distinct resolved paths attempted during import, in first-seen order.
    pub observed_assets: Vec<ObservedAsset>,
    /// Sorted, distinct format IDs selected by nested imports, including recovered failures.
    pub nested_format_ids: Vec<String>,
    pub(crate) max_dropped_severity: Option<Severity>,
}

impl ImportReport {
    /// Moves the imported scene out of the report.
    pub fn into_scene(self) -> Scene {
        self.scene
    }

    /// Returns whether the diagnostic limit caused any diagnostics to be omitted.
    pub fn diagnostics_truncated(&self) -> bool {
        self.max_dropped_severity.is_some()
    }

    /// Returns the highest severity among diagnostics omitted due to the diagnostic limit.
    pub fn max_dropped_diagnostic_severity(&self) -> Option<Severity> {
        self.max_dropped_severity
    }

    /// Returns whether the report contains a warning diagnostic.
    pub fn has_warnings(&self) -> bool {
        self.warnings().next().is_some()
    }

    /// Returns whether the report contains an error diagnostic.
    pub fn has_errors(&self) -> bool {
        self.errors().next().is_some()
    }

    /// Iterates over warning diagnostics in encounter order.
    pub fn warnings(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Warning)
    }

    /// Iterates over error diagnostics in encounter order.
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
    }

    /// Iterates over successfully loaded assets in first-seen order.
    pub fn loaded_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.observed_assets.iter().filter_map(|asset| {
            matches!(asset.status, AssetObservation::Loaded { .. }).then_some(&asset.path)
        })
    }

    /// Iterates over missing assets in first-seen order.
    pub fn missing_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.observed_assets
            .iter()
            .filter_map(|asset| (asset.status == AssetObservation::Missing).then_some(&asset.path))
    }

    /// Iterates over assets that failed for a reason other than being missing.
    pub fn failed_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.observed_assets
            .iter()
            .filter_map(|asset| (asset.status == AssetObservation::Failed).then_some(&asset.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_diagnostics_by_severity_in_encounter_order() {
        let mut report = ImportReport {
            scene: Scene::new(),
            format: FormatInfo::new("test", "Test", &[]),
            diagnostics: vec![Diagnostic::info("info", "informational only")],
            observed_assets: Vec::new(),
            nested_format_ids: Vec::new(),
            max_dropped_severity: None,
        };
        assert!(!report.has_warnings());
        assert!(!report.has_errors());
        assert_eq!(report.warnings().count(), 0);
        assert_eq!(report.errors().count(), 0);

        report.diagnostics.push(Diagnostic::error("error", "error"));
        assert!(report.has_errors());
        assert!(!report.has_warnings());
        report.diagnostics.extend([
            Diagnostic::warning("warning.first", "first warning"),
            Diagnostic::warning("warning.second", "second warning"),
        ]);
        assert!(report.has_warnings());
        assert_eq!(
            report.warnings().collect::<Vec<_>>(),
            [&report.diagnostics[2], &report.diagnostics[3]]
        );
        assert_eq!(
            report.errors().collect::<Vec<_>>(),
            [&report.diagnostics[1]]
        );
    }
}
