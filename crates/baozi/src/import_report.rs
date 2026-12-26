use baozi_import::FormatInfo;

use crate::{
    AssetObservation, AssetPath, Diagnostic, ObservedAsset, Scene, Severity, SourceLocation,
    scene::MeshId,
};

/// A validated scene and the results of importing and optionally preparing it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ImportReport {
    /// The imported scene, after the configured pipeline if present.
    pub scene: Scene,
    /// The format plugin that imported the asset.
    pub format: FormatInfo,
    /// Diagnostics emitted during import and post-processing.
    pub diagnostics: Vec<Diagnostic>,
    /// Distinct resolved paths attempted during import, in first-seen order.
    pub observed_assets: Vec<ObservedAsset>,
    pub(crate) nested_format_ids: Vec<String>,
    pub(crate) max_dropped_severity: Option<Severity>,
    /// Source IDs mapped through the configured pipeline's built-in compactions.
    #[cfg(feature = "postprocess")]
    pub postprocess_remap: Option<baozi_postprocess::ArenaRemap>,
}

impl ImportReport {
    /// Moves the imported and optionally prepared scene out of the report.
    pub fn into_scene(self) -> Scene {
        self.scene
    }

    /// Returns the sorted, distinct format IDs selected by nested imports.
    pub fn nested_format_ids(&self) -> &[String] {
        &self.nested_format_ids
    }

    /// Returns whether the diagnostic limit caused import or preparation diagnostics to be omitted.
    pub fn diagnostics_truncated(&self) -> bool {
        self.max_dropped_severity.is_some()
    }

    /// Returns the highest severity among diagnostics omitted due to the diagnostic limit.
    pub fn max_dropped_diagnostic_severity(&self) -> Option<Severity> {
        self.max_dropped_severity
    }

    /// Returns the source glTF ordinal for `mesh`, falling back to the pre-postprocess origin
    /// captured in `postprocess_remap` when a splitting pass (such as `ReorderSkinPalette`,
    /// `PreTransformVertices`, or `SplitByBoneCount`) cleared `LogicalMesh::source_index`.
    pub fn mesh_origin_source_index(&self, mesh: MeshId) -> Option<u32> {
        let current = self.scene.mesh(mesh)?;
        if let Some(index) = current.source_index {
            return Some(index);
        }
        #[cfg(feature = "postprocess")]
        {
            self.postprocess_remap
                .as_ref()
                .and_then(|remap| remap.mesh_origin_source_index(mesh))
        }
        #[cfg(not(feature = "postprocess"))]
        {
            None
        }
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
        self.paths(|status| matches!(status, AssetObservation::Loaded { .. }))
    }

    /// Iterates over missing assets in first-seen order.
    pub fn missing_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.paths(|status| status == AssetObservation::Missing)
    }

    /// Iterates over assets that failed for a reason other than being missing.
    pub fn failed_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.paths(|status| status == AssetObservation::Failed)
    }

    fn paths(
        &self,
        predicate: impl Fn(AssetObservation) -> bool,
    ) -> impl Iterator<Item = &AssetPath> {
        self.observed_assets
            .iter()
            .filter_map(move |asset| predicate(asset.status).then_some(&asset.path))
    }
}

impl From<baozi_import::ImportReport> for ImportReport {
    fn from(report: baozi_import::ImportReport) -> Self {
        let max_dropped_severity = report.max_dropped_diagnostic_severity();
        Self {
            scene: report.scene,
            format: report.format,
            diagnostics: report.diagnostics,
            observed_assets: report.observed_assets,
            nested_format_ids: report.nested_format_ids,
            max_dropped_severity,
            #[cfg(feature = "postprocess")]
            postprocess_remap: None,
        }
    }
}

/// Shared diagnostic access for import, post-processing, and export.
pub trait DiagnosticView {
    /// Returns the severity of the diagnostic.
    fn severity(&self) -> Severity;
    /// Returns the stable machine-readable identifier.
    fn code(&self) -> &'static str;
    /// Borrows the human-readable message.
    fn message(&self) -> &str;
    /// Borrows the source location when the operation has one.
    fn location(&self) -> Option<&SourceLocation> {
        None
    }
}

impl DiagnosticView for Diagnostic {
    fn severity(&self) -> Severity {
        self.severity
    }
    fn code(&self) -> &'static str {
        self.code
    }
    fn message(&self) -> &str {
        &self.message
    }
    fn location(&self) -> Option<&SourceLocation> {
        self.location.as_ref()
    }
}

#[cfg(feature = "postprocess")]
impl DiagnosticView for baozi_postprocess::PostProcessDiagnostic {
    fn severity(&self) -> Severity {
        Severity::Warning
    }
    fn code(&self) -> &'static str {
        self.code
    }
    fn message(&self) -> &str {
        &self.message
    }
}

#[cfg(any(
    feature = "export-gltf",
    feature = "export-stl",
    feature = "export-obj",
    feature = "export-ply",
    feature = "export-3mf",
    feature = "export-usd",
    feature = "export-urdf",
    feature = "export-mjcf",
))]
impl DiagnosticView for baozi_export::ExportDiagnostic {
    fn severity(&self) -> Severity {
        Severity::Warning
    }
    fn code(&self) -> &'static str {
        self.code
    }
    fn message(&self) -> &str {
        &self.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_warnings_and_errors_on_the_facade_report() {
        let mut report = ImportReport {
            scene: Scene::new(),
            format: FormatInfo::new("test", "Test", &[]),
            diagnostics: Vec::new(),
            observed_assets: Vec::new(),
            nested_format_ids: Vec::new(),
            max_dropped_severity: None,
            #[cfg(feature = "postprocess")]
            postprocess_remap: None,
        };
        assert!(!report.has_warnings());
        assert!(!report.has_errors());
        assert_eq!(report.warnings().count(), 0);
        assert_eq!(report.errors().count(), 0);

        report.diagnostics.extend([
            Diagnostic::warning("warning", "first warning"),
            Diagnostic::info("info", "informational only"),
        ]);
        assert!(report.has_warnings());
        assert!(!report.has_errors());
        report.diagnostics.push(Diagnostic::error("error", "error"));
        assert!(report.has_errors());
        assert_eq!(
            report.warnings().collect::<Vec<_>>(),
            [&report.diagnostics[0]]
        );
        assert_eq!(
            report.errors().collect::<Vec<_>>(),
            [&report.diagnostics[2]]
        );
    }

    #[cfg(feature = "postprocess")]
    #[test]
    fn reports_dropped_severity_from_import_and_postprocessing() {
        use baozi_import::{FormatImporter, FormatRegistry, ImportContext};
        use baozi_postprocess::PostProcessPass;

        use crate::{ImportError, ImportLimits, Importer, PassContext, Pipeline, PostProcessError};

        struct Format;
        impl FormatImporter for Format {
            fn info(&self) -> FormatInfo {
                FormatInfo::new("test", "Test", &["toy"])
            }

            fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
                context.warn(Diagnostic::error("test.import", "error from import"));
                Ok(Scene::new())
            }
        }

        struct Pass;
        impl PostProcessPass for Pass {
            fn name(&self) -> &'static str {
                "test.prepare"
            }

            fn run(
                &self,
                _: &mut Scene,
                context: &mut PassContext<'_>,
            ) -> Result<(), PostProcessError> {
                context.warn(self.name(), "warning from post-processing");
                Ok(())
            }
        }

        for (limit, dropped) in [
            (0, Some(Severity::Error)),
            (1, Some(Severity::Warning)),
            (2, None),
        ] {
            let report = Importer::new(FormatRegistry::new())
                .with_format(Format)
                .with_limits(ImportLimits::default().with_max_diagnostics(limit))
                .with_postprocess(Pipeline::new().with(Pass))
                .read_bytes("test.toy", b"model")
                .unwrap();
            assert_eq!(report.diagnostics.len(), limit);
            assert_eq!(report.diagnostics_truncated(), dropped.is_some());
            assert_eq!(report.max_dropped_diagnostic_severity(), dropped);
        }
    }
}
