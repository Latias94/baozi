use baozi_core::SharedBytes;
use std::fmt;

#[cfg(feature = "postprocess")]
use baozi_import::ImportErrorKind;
use baozi_import::{FormatImporter, FormatRegistry, ProgressEvent};

use crate::{
    AssetDependency, AssetIo, AssetPath, CancellationToken, FormatProbe, ImageLoadPolicy,
    ImportError, ImportLimits, ImportMode, ImportOption, ImportOptions, ImportReport, SceneSummary,
};
#[cfg(feature = "postprocess")]
use crate::{Diagnostic, Pipeline, PostProcessFlags, Severity};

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
    /// Creates an importer with the supplied format registry.
    pub fn new(registry: FormatRegistry) -> Self {
        let inner = baozi_import::Importer::new(registry);
        #[cfg(feature = "draco")]
        let inner = inner.with_fallback_option(crate::formats::gltf::DracoDecoderFactory::new(
            crate::formats::default_draco,
        ));
        Self {
            inner,
            #[cfg(feature = "postprocess")]
            pipeline: None,
        }
    }

    /// Borrows the configured format registry.
    pub fn registry(&self) -> &FormatRegistry {
        self.inner.registry()
    }

    /// Borrows the registry for plugin registration or replacement.
    pub fn registry_mut(&mut self) -> &mut FormatRegistry {
        self.inner.registry_mut()
    }

    /// Detects the format from an in-memory header and filename without importing the scene.
    pub fn probe_bytes(&self, name: &str, bytes: &[u8]) -> Result<FormatProbe, ImportError> {
        self.inner.probe_bytes(name, bytes)
    }

    /// Detects an asset's format through its backend without importing the scene.
    pub fn probe_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<FormatProbe, ImportError> {
        self.inner.probe_asset(io, path)
    }

    /// Returns whether a plugin advertises the extension, ignoring ASCII case and a leading dot.
    pub fn supports_extension(&self, ext: &str) -> bool {
        self.inner.supports_extension(ext)
    }

    /// Registers a new format plugin with a unique format ID.
    pub fn register(&mut self, format: impl FormatImporter) -> Result<(), ImportError> {
        self.inner.register(format)
    }

    /// Adds a format plugin or replaces an existing plugin with the same ID.
    pub fn with_format(mut self, format: impl FormatImporter) -> Self {
        self.inner = self.inner.with_format(format);
        self
    }

    /// Returns the default options used for calls without an explicit override.
    pub fn options(&self) -> &ImportOptions {
        self.inner.options()
    }

    /// Returns the format ID used by default instead of automatic probing, if any.
    pub fn format_id(&self) -> Option<&str> {
        self.inner.format_id()
    }

    /// Selects a registered format by default for both import and discovery.
    pub fn with_format_id(mut self, id: impl Into<String>) -> Self {
        self.inner = self.inner.with_format_id(id);
        self
    }

    /// Clears any default explicit format ID so calls probe automatically.
    pub fn without_format_id(mut self) -> Self {
        self.inner = self.inner.without_format_id();
        self
    }

    /// Replaces the default options while retaining the registry and pipeline.
    pub fn with_options(mut self, options: ImportOptions) -> Self {
        self.inner = self.inner.with_options(options);
        self
    }

    /// Returns the default resource limits.
    pub fn limits(&self) -> &ImportLimits {
        self.inner.limits()
    }

    /// Returns the default recovery policy.
    pub fn mode(&self) -> ImportMode {
        self.inner.mode()
    }

    /// Returns the default policy for loading authored images.
    pub fn image_load_policy(&self) -> ImageLoadPolicy {
        self.inner.image_load_policy()
    }

    /// Borrows the native pool used for parallel decoding and post-processing, if configured.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn thread_pool(&self) -> Option<&crate::ThreadPool> {
        self.inner.thread_pool()
    }

    /// Retrieves the configured option of type `T`, if present.
    pub fn option<T: ImportOption>(&self) -> Option<&T> {
        self.inner.option()
    }

    /// Returns the token used by the default import options.
    pub fn cancellation(&self) -> &CancellationToken {
        self.inner.cancellation()
    }

    /// Sets the default resource limits.
    pub fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.inner = self.inner.with_limits(limits);
        self
    }

    /// Sets the default recovery policy.
    pub fn with_mode(mut self, mode: ImportMode) -> Self {
        self.inner = self.inner.with_mode(mode);
        self
    }

    /// Sets the default policy for loading authored images.
    pub fn with_image_load_policy(mut self, policy: ImageLoadPolicy) -> Self {
        self.inner = self.inner.with_image_load_policy(policy);
        self
    }

    /// Installs the default native pool for parallel decoding and post-processing.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn with_thread_pool(mut self, pool: std::sync::Arc<crate::ThreadPool>) -> Self {
        self.inner = self.inner.with_thread_pool(pool);
        self
    }

    /// Stores a typed format option, replacing the previous option of the same type.
    pub fn with_option<T: ImportOption>(mut self, option: T) -> Self {
        self.inner = self.inner.with_option(option);
        self
    }

    /// Selects the default numeric validation preset for Strict glTF imports.
    /// Explicit numeric tolerances in the glTF options take precedence.
    pub fn with_gltf_strict_preset(self, preset: baozi_import::GltfStrictPreset) -> Self {
        self.with_option(preset)
    }

    /// Replaces the default cooperative cancellation token.
    pub fn with_cancellation(mut self, token: CancellationToken) -> Self {
        self.inner = self.inner.with_cancellation(token);
        self
    }

    /// Observes progress through discovery, import, and the configured pipeline.
    /// `complete` follows validation and any post-processing of the final scene.
    pub fn with_progress(
        mut self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.with_progress(callback);
        self
    }

    #[cfg(feature = "postprocess")]
    /// Runs a pipeline after successful format import.
    pub fn with_postprocess(mut self, pipeline: Pipeline) -> Self {
        self.pipeline = Some(pipeline);
        self
    }

    #[cfg(feature = "postprocess")]
    /// Replaces the configured pipeline with the selected built-in passes.
    pub fn with_flags(self, flags: PostProcessFlags) -> Self {
        self.with_postprocess(Pipeline::from_flags(flags))
    }

    /// Imports a self-contained asset, using the name as a format hint.
    pub fn read_bytes(&self, name: &str, bytes: &[u8]) -> Result<ImportReport, ImportError> {
        self.read_bytes_with(name, bytes, self.options())
    }

    /// Imports bytes with operation-specific options and the configured pipeline.
    pub fn read_bytes_with(
        &self,
        name: &str,
        bytes: &[u8],
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.load(options, |options| {
            self.inner.read_bytes_with(name, bytes, options)
        })
    }

    /// Imports shared primary bytes without copying them, then runs any configured pipeline.
    ///
    /// Use [`Self::read_asset`] when the source needs an IO backend for sidecars.
    pub fn read_shared_bytes(
        &self,
        name: &str,
        bytes: SharedBytes,
    ) -> Result<ImportReport, ImportError> {
        self.read_shared_bytes_with(name, bytes, self.options())
    }

    /// Imports shared bytes with operation-specific options.
    pub fn read_shared_bytes_with(
        &self,
        name: &str,
        bytes: SharedBytes,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.load(options, |options| {
            self.inner.read_shared_bytes_with(name, bytes, options)
        })
    }

    /// Imports an asset and its dependencies through the supplied IO namespace.
    pub fn read_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<ImportReport, ImportError> {
        self.read_asset_with(io, path, self.options())
    }

    /// Imports an asset through an IO backend with operation-specific options.
    pub fn read_asset_with(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.load(options, |options| {
            self.inner.read_asset_with(io, path, options)
        })
    }

    /// Imports a native file and its relative dependencies.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn read_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<ImportReport, ImportError> {
        self.read_file_with(path, self.options())
    }

    /// Imports a native file with operation-specific options.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn read_file_with(
        &self,
        path: impl AsRef<std::path::Path>,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.load(options, |options| self.inner.read_file_with(path, options))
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
assert_eq!(scenes, [baozi::SceneSummary::new(0, Some("Preview".into()), false)]);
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

    /// Lists scenes in memory using operation-specific options.
    #[cfg_attr(
        feature = "format-gltf",
        doc = r##"

```
let options = baozi::ImportOptions::new().with_format_id("gltf");
let scenes = baozi::Importer::default().list_scenes_bytes_with(
    "preview.asset",
    br#"{"asset":{"version":"2.0"},"scenes":[{"name":"Preview"}]}"#,
    &options,
)?;
assert_eq!(scenes, [baozi::SceneSummary::new(0, Some("Preview".into()), false)]);
# Ok::<(), baozi::ImportError>(())
```
"##
    )]
    pub fn list_scenes_bytes_with(
        &self,
        name: &str,
        bytes: &[u8],
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_bytes_with(name, bytes, options)
    }

    /// Lists source scenes without copying the shared primary payload.
    pub fn list_scenes_shared_bytes(
        &self,
        name: &str,
        bytes: SharedBytes,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_shared_bytes(name, bytes)
    }

    /// Lists scenes in shared bytes using operation-specific options.
    pub fn list_scenes_shared_bytes_with(
        &self,
        name: &str,
        bytes: SharedBytes,
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner
            .list_scenes_shared_bytes_with(name, bytes, options)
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

    /// Lists scenes through an asset IO backend using operation-specific options.
    pub fn list_scenes_asset_with(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_asset_with(io, path, options)
    }

    /// Lists scenes in a native file without importing or postprocessing them.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_scenes_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_file(path)
    }

    /// Lists scenes in a native file using operation-specific options.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_scenes_file_with(
        &self,
        path: impl AsRef<std::path::Path>,
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.inner.list_scenes_file_with(path, options)
    }

    /// Lists authored dependencies of an in-memory asset.
    pub fn list_dependencies_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner.list_dependencies_bytes(name, bytes)
    }

    /// Lists dependencies in memory using operation-specific options.
    pub fn list_dependencies_bytes_with(
        &self,
        name: &str,
        bytes: &[u8],
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner
            .list_dependencies_bytes_with(name, bytes, options)
    }

    /// Lists dependencies without copying the shared primary payload.
    pub fn list_dependencies_shared_bytes(
        &self,
        name: &str,
        bytes: SharedBytes,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner.list_dependencies_shared_bytes(name, bytes)
    }

    /// Lists dependencies in shared bytes using operation-specific options.
    pub fn list_dependencies_shared_bytes_with(
        &self,
        name: &str,
        bytes: SharedBytes,
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner
            .list_dependencies_shared_bytes_with(name, bytes, options)
    }

    /// Discovers dependencies and can inspect material libraries present in the backend.
    pub fn list_dependencies_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner.list_dependencies_asset(io, path)
    }

    /// Lists dependencies through an asset IO backend using operation-specific options.
    pub fn list_dependencies_asset_with(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner.list_dependencies_asset_with(io, path, options)
    }

    /// Discovers dependencies of a native asset without decoding its geometry.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_dependencies_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner.list_dependencies_file(path)
    }

    /// Lists dependencies of a native asset using operation-specific options.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_dependencies_file_with(
        &self,
        path: impl AsRef<std::path::Path>,
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.inner.list_dependencies_file_with(path, options)
    }

    fn load(
        &self,
        options: &ImportOptions,
        import: impl FnOnce(&ImportOptions) -> Result<baozi_import::ImportReport, ImportError>,
    ) -> Result<ImportReport, ImportError> {
        #[cfg(feature = "postprocess")]
        if let Some(pipeline) = &self.pipeline {
            let report = if let Some(callback) = options.shared_progress() {
                import(&options.clone().with_progress(move |event| {
                    callback(ProgressEvent::new(
                        if event.stage == "complete" {
                            "import_complete"
                        } else {
                            event.stage
                        },
                        event
                            .fraction
                            .map(|fraction| fraction.clamp(0.0, 1.0) * 0.5),
                        event.path,
                    ));
                }))?
            } else {
                import(options)?
            };
            return Self::prepare(report.into(), pipeline, options);
        }
        import(options).map(ImportReport::from)
    }

    #[cfg(feature = "postprocess")]
    fn prepare(
        mut report: ImportReport,
        pipeline: &Pipeline,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        let limits = options.limits();
        let max_diagnostics = limits
            .max_diagnostics
            .saturating_sub(report.diagnostics.len());
        let path = report.observed_assets[0].path.clone();
        let progress = |event: crate::postprocess::PostProcessProgress<'_>| {
            if event.fraction < 1.0
                && let Some(callback) = options.progress()
            {
                let fraction = (0.5 + event.fraction * 0.5).min(1.0 - f32::EPSILON);
                callback(ProgressEvent::new(event.pass, Some(fraction), &path));
            }
        };
        let mut context = crate::postprocess::PassContext::default()
            .with_cancellation(options.cancellation().clone())
            .with_max_diagnostics(max_diagnostics)
            .with_arena_remap(&report.scene);
        if options.progress().is_some() {
            context = context.with_progress(&progress);
        }
        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        if let Some(pool) = options.thread_pool() {
            context = context.with_thread_pool(pool);
        }
        let result =
            pipeline
                .run_with(&mut report.scene, &mut context)
                .map_err(|error| -> ImportError {
                    if matches!(
                        error.kind(),
                        crate::postprocess::PostProcessErrorKind::Cancelled
                    ) {
                        ImportErrorKind::Cancelled.into()
                    } else {
                        ImportErrorKind::Processing(Box::new(error)).into()
                    }
                });
        report.postprocess_remap = context.take_arena_remap();
        report.max_dropped_severity = report
            .max_dropped_severity
            .max(context.max_dropped_severity().map(import_severity));
        report
            .diagnostics
            .extend(context.into_diagnostics().into_iter().map(
                |diagnostic| match import_severity(diagnostic.severity) {
                    Severity::Info => Diagnostic::info(diagnostic.code, diagnostic.message),
                    Severity::Warning => Diagnostic::warning(diagnostic.code, diagnostic.message),
                    Severity::Error => Diagnostic::error(diagnostic.code, diagnostic.message),
                },
            ));
        let result = result.and_then(|()| {
            limits.validate_scene_with_cancellation(&report.scene, options.cancellation())?;
            if options.cancellation().is_cancelled() {
                return Err(ImportErrorKind::Cancelled.into());
            }
            if let Some(callback) = options.progress() {
                callback(ProgressEvent::new("complete", Some(1.0), &path));
            }
            if options.cancellation().is_cancelled() {
                return Err(ImportErrorKind::Cancelled.into());
            }
            Ok(())
        });
        if let Err(error) = result {
            return Err(error.with_import_context(
                Some(report.format),
                Some(path),
                report.observed_assets,
                report.diagnostics,
            ));
        }
        Ok(report)
    }
}

#[cfg(feature = "postprocess")]
fn import_severity(severity: baozi_postprocess::Severity) -> Severity {
    match severity {
        baozi_postprocess::Severity::Info => Severity::Info,
        baozi_postprocess::Severity::Warning => Severity::Warning,
        baozi_postprocess::Severity::Error => Severity::Error,
    }
}
