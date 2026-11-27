use std::any::Any;
use std::fmt;
use std::sync::Arc;

#[cfg(feature = "postprocess")]
use baozi_import::ImportErrorKind;
use baozi_import::{FormatImporter, FormatRegistry, ProgressEvent};

use crate::{
    AssetIo, AssetPath, CancellationToken, ImportError, ImportLimits, ImportMode, ImportReport,
    SceneSummary,
};
#[cfg(feature = "postprocess")]
use crate::{Diagnostic, Pipeline, PostProcessFlags};

/// A reusable importer configured with built-in or application-provided plugins.
pub struct Importer {
    inner: baozi_import::Importer,
    #[cfg(feature = "postprocess")]
    pipeline: Option<Pipeline>,
}

impl fmt::Debug for Importer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("Importer");
        debug.field("inner", &self.inner);
        #[cfg(feature = "postprocess")]
        debug.field("has_pipeline", &self.pipeline.is_some());
        debug.finish()
    }
}

impl Default for Importer {
    fn default() -> Self {
        let mut registry = FormatRegistry::new();
        crate::formats::register(&mut registry);
        Self::new(registry)
    }
}

impl Importer {
    pub fn new(registry: FormatRegistry) -> Self {
        Self {
            inner: baozi_import::Importer::new(registry),
            #[cfg(feature = "postprocess")]
            pipeline: None,
        }
    }

    pub fn registry(&self) -> &FormatRegistry {
        self.inner.registry()
    }

    pub fn registry_mut(&mut self) -> &mut FormatRegistry {
        self.inner.registry_mut()
    }

    pub fn register(&mut self, format: impl FormatImporter) -> Result<(), ImportError> {
        self.registry_mut().register(format)
    }

    pub fn limits(&self) -> &ImportLimits {
        self.inner.limits()
    }

    pub fn mode(&self) -> ImportMode {
        self.inner.mode()
    }

    /// Retrieves the configured option of type `T`, if present.
    pub fn option<T: 'static>(&self) -> Option<&T> {
        self.inner.option()
    }

    pub fn cancellation(&self) -> &CancellationToken {
        self.inner.cancellation()
    }

    pub fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.inner = self.inner.with_limits(limits);
        self
    }

    pub fn with_mode(mut self, mode: ImportMode) -> Self {
        self.inner = self.inner.with_mode(mode);
        self
    }

    pub fn with_option<T: Any + Send + Sync>(mut self, option: T) -> Self {
        self.inner = self.inner.with_option(option);
        self
    }

    pub fn with_cancellation(mut self, token: CancellationToken) -> Self {
        self.inner = self.inner.with_cancellation(token);
        self
    }

    /// Observes scene discovery and import. In an import, `complete` marks scene
    /// validation before any separately configured postprocessing.
    pub fn with_progress(
        mut self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.with_progress(callback);
        self
    }

    #[cfg(feature = "postprocess")]
    pub fn with_postprocess(mut self, pipeline: Pipeline) -> Self {
        self.pipeline = Some(pipeline);
        self
    }

    #[cfg(feature = "postprocess")]
    pub fn with_flags(self, flags: PostProcessFlags) -> Self {
        self.with_postprocess(Pipeline::from_flags(flags))
    }

    pub fn read_bytes(&self, name: &str, bytes: &[u8]) -> Result<ImportReport, ImportError> {
        let report = self.inner.read_bytes(name, bytes);
        #[cfg(feature = "postprocess")]
        let report = self.prepare(report?);
        report
    }

    /// Imports shared primary bytes without copying them, then runs any configured pipeline.
    ///
    /// Use [`Self::read_asset`] when the source needs an IO backend for sidecars.
    pub fn read_shared_bytes(
        &self,
        name: &str,
        bytes: Arc<[u8]>,
    ) -> Result<ImportReport, ImportError> {
        let report = self.inner.read_shared_bytes(name, bytes);
        #[cfg(feature = "postprocess")]
        let report = self.prepare(report?);
        report
    }

    pub fn read_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<ImportReport, ImportError> {
        let report = self.inner.read_asset(io, path);
        #[cfg(feature = "postprocess")]
        let report = self.prepare(report?);
        report
    }

    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn read_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<ImportReport, ImportError> {
        let report = self.inner.read_file(path);
        #[cfg(feature = "postprocess")]
        let report = self.prepare(report?);
        report
    }

    /// Lists scenes in an in-memory asset without importing or postprocessing it.
    /// The name supplies a format hint.
    #[cfg_attr(
        feature = "format-gltf",
        doc = r##"

```
let scenes = baozi::Importer::default().list_scenes_bytes(
    "preview.gltf",
    br#"{"asset":{"version":"2.0"},"scenes":[{"name":"Preview"}]}"#,
)?;
assert_eq!(scenes, [baozi::SceneSummary {
    index: 0,
    name: Some("Preview".into()),
    is_default: false,
}]);
# Ok::<(), baozi::ImportError>(())
```
"##
    )]
    pub fn list_scenes_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_bytes(name, bytes)
    }

    /// Lists scenes through an asset IO backend without importing or
    /// postprocessing them.
    pub fn list_scenes_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_asset(io, path)
    }

    /// Lists scenes in a native file without importing or postprocessing them.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_scenes_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_file(path)
    }

    #[cfg(feature = "postprocess")]
    fn prepare(&self, mut report: ImportReport) -> Result<ImportReport, ImportError> {
        let Some(pipeline) = &self.pipeline else {
            return Ok(report);
        };
        let limits = self.inner.limits();
        let max_diagnostics = limits
            .max_diagnostics
            .saturating_sub(report.diagnostics.len());
        let mut context =
            crate::postprocess::PassContext::new(Some(self.inner.cancellation().flag()))
                .with_max_diagnostics(max_diagnostics);
        pipeline
            .run_with(&mut report.scene, &mut context)
            .map_err(|error| {
                if matches!(
                    error.kind(),
                    crate::postprocess::PostProcessErrorKind::Cancelled
                ) {
                    ImportErrorKind::Cancelled
                } else {
                    ImportErrorKind::Processing(Box::new(error))
                }
            })?;
        limits.validate_scene(&report.scene)?;
        report.diagnostics.extend(
            context
                .into_diagnostics()
                .into_iter()
                .map(|warning| Diagnostic::warning(warning.pass, warning.message)),
        );
        Ok(report)
    }
}
