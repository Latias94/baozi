//! Export dispatch and the format plugins selected by facade features.

use std::ops::{Deref, DerefMut};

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
    #[cfg(feature = "export-obj")]
    pub use baozi_export::formats::obj;
    #[cfg(feature = "export-ply")]
    pub use baozi_export::formats::ply;
    #[cfg(feature = "export-stl")]
    pub use baozi_export::formats::stl;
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
    #[cfg(feature = "export-obj")]
    pub use obj::ObjExporter;
    #[cfg(feature = "export-ply")]
    pub use ply::{PlyEncoding, PlyExporter};
    #[cfg(feature = "export-stl")]
    pub use stl::{StlEncoding, StlExporter};
    #[cfg(feature = "export-3mf")]
    pub use threemf::{ThreeMfCompression, ThreeMfExportOptions, ThreeMfExporter};
    #[cfg(feature = "export-usd")]
    pub use usd::{UsdEncoding, UsdExportOptions, UsdExporter};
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
        Self::new(registry)
    }
}

impl Exporter {
    /// Creates an exporter with the supplied registry and default options.
    pub fn new(registry: ExportRegistry) -> Self {
        Self(baozi_export::Exporter::new(registry))
    }

    /// Adds a plugin or replaces the plugin registered under the same format ID.
    pub fn with_format(self, exporter: impl FormatExporter) -> Self {
        Self(self.0.with_format(exporter))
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
}

impl Deref for Exporter {
    type Target = baozi_export::Exporter;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Exporter {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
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
