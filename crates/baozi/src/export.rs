//! Export dispatch and the format plugins selected by facade features.

use std::io::Write;

use crate::Scene;

pub use baozi_export::{
    CancellationToken, ExportContext, ExportDiagnostic, ExportError, ExportErrorKind,
    ExportFormatInfo, ExportMode, ExportOption, ExportOptions, ExportRegistry, ExportReport,
    ExportSink, ExportedAssets, FormatExporter, ProgressCallback, ProgressEvent, SidecarPolicy,
    StagedExportAsset, util,
};
pub use formats::*;

/// Format plugins and their typed options.
pub mod formats {
    #[cfg(feature = "export-mjcf")]
    pub use baozi_export::formats::mjcf;
    #[cfg(feature = "export-obj")]
    pub use baozi_export::formats::obj;
    #[cfg(feature = "export-ply")]
    pub use baozi_export::formats::ply;
    #[cfg(feature = "export-stl")]
    pub use baozi_export::formats::stl;
    #[cfg(feature = "export-urdf")]
    pub use baozi_export::formats::urdf;
    #[cfg(feature = "export-3mf")]
    pub use baozi_export_3mf as threemf;
    #[cfg(feature = "export-gltf")]
    pub use baozi_export_gltf as gltf;
    #[cfg(feature = "export-usd")]
    pub use baozi_export_usd as usd;

    #[cfg(feature = "export-gltf")]
    pub use gltf::{
        GltfBufferLayout, GltfCompression, GltfExportExtension, GltfExportExtensionContext,
        GltfExportExtensions, GltfExportOptions, GltfExporter, GltfExtensionTarget,
        GltfImageLayout,
    };
    #[cfg(feature = "export-mjcf")]
    pub use mjcf::MjcfExporter;
    #[cfg(feature = "export-obj")]
    pub use obj::ObjExporter;
    #[cfg(feature = "export-ply")]
    pub use ply::{PlyEncoding, PlyExporter};
    #[cfg(feature = "export-stl")]
    pub use stl::{StlEncoding, StlExporter};
    #[cfg(feature = "export-3mf")]
    pub use threemf::{ThreeMfCompression, ThreeMfExportOptions, ThreeMfExporter};
    #[cfg(feature = "export-urdf")]
    pub use urdf::UrdfExporter;
    #[cfg(feature = "export-usd")]
    pub use usd::{UsdEncoding, UsdExportOptions, UsdExporter, UsdPhysicsDialect};
}

/// A scene exporter configured with the enabled built-in formats or a custom registry.
#[derive(Debug)]
pub struct Exporter(baozi_export::Exporter);

impl Default for Exporter {
    fn default() -> Self {
        let mut registry = ExportRegistry::new();
        #[cfg(feature = "export-gltf")]
        registry
            .register(GltfExporter)
            .expect("unique built-in format");
        #[cfg(feature = "export-stl")]
        registry
            .register(StlExporter)
            .expect("unique built-in format");
        #[cfg(feature = "export-obj")]
        registry
            .register(ObjExporter)
            .expect("unique built-in format");
        #[cfg(feature = "export-ply")]
        registry
            .register(PlyExporter)
            .expect("unique built-in format");
        #[cfg(feature = "export-3mf")]
        registry
            .register(ThreeMfExporter)
            .expect("unique built-in format");
        #[cfg(feature = "export-usd")]
        registry
            .register(UsdExporter)
            .expect("unique built-in format");
        #[cfg(feature = "export-urdf")]
        registry
            .register(UrdfExporter)
            .expect("unique built-in format");
        #[cfg(feature = "export-mjcf")]
        registry
            .register(MjcfExporter)
            .expect("unique built-in format");
        Self::new(registry)
    }
}

impl Exporter {
    /// Creates an exporter with the supplied registry and default options.
    pub fn new(registry: ExportRegistry) -> Self {
        Self(baozi_export::Exporter::new(registry))
    }

    /// Borrows the configured export registry.
    pub fn registry(&self) -> &ExportRegistry {
        self.0.registry()
    }

    /// Borrows the registry for plugin registration or replacement.
    pub fn registry_mut(&mut self) -> &mut ExportRegistry {
        self.0.registry_mut()
    }

    /// Registers an additional encoder.
    pub fn register(&mut self, exporter: impl FormatExporter) -> Result<(), ExportError> {
        self.0.register(exporter)
    }

    /// Adds a plugin or replaces the plugin registered under the same format ID.
    pub fn with_format(self, exporter: impl FormatExporter) -> Self {
        Self(self.0.with_format(exporter))
    }

    /// Returns the default options used by exports without a per-call override.
    pub fn options(&self) -> &ExportOptions {
        self.0.options()
    }

    /// Returns the default loss policy.
    pub fn mode(&self) -> ExportMode {
        self.0.mode()
    }

    /// Returns the default maximum number of retained diagnostics per export.
    pub fn max_diagnostics(&self) -> usize {
        self.0.max_diagnostics()
    }

    /// Returns the default encoder ID, if one is configured.
    pub fn format_id(&self) -> Option<&str> {
        self.0.format_id()
    }

    /// Returns the configured default option of type `T`, if present.
    pub fn option<T: ExportOption>(&self) -> Option<&T> {
        self.0.option()
    }

    /// Returns the token used for cancellation with the default export options.
    pub fn cancellation(&self) -> &CancellationToken {
        self.0.cancellation()
    }

    /// Sets the options for exports that supply no per-call options.
    pub fn with_options(self, options: ExportOptions) -> Self {
        Self(self.0.with_options(options))
    }

    /// Sets the default loss policy.
    pub fn with_mode(self, mode: ExportMode) -> Self {
        Self(self.0.with_mode(mode))
    }

    /// Limits the number of retained diagnostics per export.
    pub fn with_max_diagnostics(self, max_diagnostics: usize) -> Self {
        Self(self.0.with_max_diagnostics(max_diagnostics))
    }

    /// Selects a default format ID in place of inferring one from the filename.
    pub fn with_format_id(self, format_id: impl Into<String>) -> Self {
        Self(self.0.with_format_id(format_id))
    }

    /// Clears the default format ID so exports use the filename extension.
    pub fn without_format_id(self) -> Self {
        Self(self.0.without_format_id())
    }

    /// Sets a default option, replacing any previous value of its type.
    pub fn with_option<T: ExportOption>(self, option: T) -> Self {
        Self(self.0.with_option(option))
    }

    /// Sets the cancellation token used by exports with default options.
    pub fn with_cancellation(self, token: CancellationToken) -> Self {
        Self(self.0.with_cancellation(token))
    }

    /// Observes progress on exports with default options.
    pub fn with_progress(
        self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        Self(self.0.with_progress(callback))
    }

    /// Writes a single asset. A late encoding, cancellation, or I/O error can leave a partial stream.
    pub fn export_to_writer(
        &self,
        name: &str,
        scene: &Scene,
        writer: impl Write,
    ) -> Result<ExportReport, ExportError> {
        self.0.export_to_writer(name, scene, writer)
    }

    /// Writes a single asset using the supplied export options.
    pub fn export_to_writer_with(
        &self,
        name: &str,
        scene: &Scene,
        writer: impl Write,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        self.0.export_to_writer_with(name, scene, writer, options)
    }

    /// Returns a self-contained asset and its diagnostics.
    pub fn export_to_bytes(
        &self,
        name: &str,
        scene: &Scene,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        self.0.export_to_bytes(name, scene)
    }

    /// Returns a self-contained asset using the supplied export options.
    pub fn export_to_bytes_with(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        self.0.export_to_bytes_with(name, scene, options)
    }

    /// Returns an owned primary asset, its sidecars, and the export report.
    pub fn export_to_memory(
        &self,
        name: &str,
        scene: &Scene,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        self.0.export_to_memory(name, scene)
    }

    /// Returns an owned asset bundle using the supplied export options.
    pub fn export_to_memory_with(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        self.0.export_to_memory_with(name, scene, options)
    }

    /// Publishes assets to a sink, with the primary asset written last.
    ///
    /// See [`baozi_export::Exporter::export_to_sink`] for staging and cancellation behavior.
    pub fn export_to_sink(
        &self,
        name: &str,
        scene: &Scene,
        sink: impl ExportSink,
    ) -> Result<ExportReport, ExportError> {
        self.0.export_to_sink(name, scene, sink)
    }

    /// Publishes assets to a sink using the supplied export options.
    pub fn export_to_sink_with(
        &self,
        name: &str,
        scene: &Scene,
        sink: impl ExportSink,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        self.0.export_to_sink_with(name, scene, sink, options)
    }

    /// Writes the primary asset and its sidecars to a native directory.
    ///
    /// See [`baozi_export::Exporter::export_to_file`] for publication and rollback behavior.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn export_to_file(
        &self,
        path: impl AsRef<std::path::Path>,
        scene: &Scene,
    ) -> Result<ExportReport, ExportError> {
        self.0.export_to_file(path, scene)
    }

    /// Writes native files using the supplied export options.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn export_to_file_with(
        &self,
        path: impl AsRef<std::path::Path>,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        self.0.export_to_file_with(path, scene, options)
    }
}

/// Exports a scene as one self-contained asset with the format implied by `name`.
pub fn export_bytes(name: &str, scene: &Scene) -> Result<(Vec<u8>, ExportReport), ExportError> {
    Exporter::default().export_to_bytes(name, scene)
}

/// Exports a scene to a native file and any sidecars required by its format.
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub fn export_file(
    path: impl AsRef<std::path::Path>,
    scene: &Scene,
) -> Result<ExportReport, ExportError> {
    Exporter::default().export_to_file(path, scene)
}
