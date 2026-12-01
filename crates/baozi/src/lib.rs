#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Load 3D assets into owned scenes and prepare them with composable passes.

pub mod formats;
mod import_report;
mod importer;

pub use baozi_core as scene;
pub use baozi_core::{
    Aabb, CancellationToken, Mat4, Quat, Scene, SceneSpace, SharedBytes, Validated, Vec2, Vec3,
    Vec4,
};
#[cfg(feature = "draco")]
pub use baozi_draco as draco;
#[cfg(feature = "eval")]
pub use baozi_eval as eval;
#[cfg(feature = "eval")]
pub use baozi_eval::EvalError;
#[cfg(feature = "image-codec")]
pub use baozi_image_codec as image_codec;
pub use baozi_import as import;
#[cfg(feature = "archive")]
pub use baozi_import::ZipAssetIo;
pub use baozi_import::io;
pub use baozi_import::{
    AssetDependency, AssetIo, AssetObservation, AssetPath, CustomPropertiesOptions, DependencyKind,
    Diagnostic, ImageLoadPolicy, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    ImportOption, ImportOptions, IoError, MemoryAssetIo, ObservedAsset, PathError, ProgressEvent,
    SceneSummary, Severity, SourceLocation,
};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use baozi_import::{ExternalRefPolicy, FsAssetIo};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
pub use baozi_import::{ThreadPool, ThreadPoolBuilder};
#[cfg(feature = "postprocess")]
pub use baozi_postprocess as postprocess;
#[cfg(feature = "postprocess")]
pub use baozi_postprocess::{
    PassContext, Pipeline, PostProcessError, PostProcessErrorKind, PostProcessFlags,
};

pub use import_report::{DiagnosticView, ImportReport};
pub use importer::Importer;

/// Loads a model and its external resources from the model's directory.
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub fn load_file(path: impl AsRef<std::path::Path>) -> Result<ImportReport, ImportError> {
    Importer::default().read_file(path)
}

/// Loads a self-contained asset from memory. The name supplies a format hint.
#[cfg_attr(
    feature = "format-stl",
    doc = r#"

```
let stl = b"solid triangle
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 1 0 0
      vertex 0 1 0
    endloop
  endfacet
endsolid triangle";
let report = baozi::load_bytes("triangle.stl", stl)?;
assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 1);
# Ok::<(), baozi::ImportError>(())
```
"#
)]
pub fn load_bytes(name: &str, bytes: &[u8]) -> Result<ImportReport, ImportError> {
    Importer::default().read_bytes(name, bytes)
}

#[cfg(any(
    feature = "export-gltf",
    feature = "export-stl",
    feature = "export-obj",
    feature = "export-ply",
    feature = "export-3mf",
    feature = "export-usd",
))]
pub use export_api::*;

#[cfg(any(
    feature = "export-gltf",
    feature = "export-stl",
    feature = "export-obj",
    feature = "export-ply",
    feature = "export-3mf",
    feature = "export-usd",
))]
mod export_api {
    use super::Scene;

    pub use baozi_export as export;
    pub use baozi_export::{
        ExportError, ExportErrorKind, ExportMode, ExportOption, ExportOptions, ExportReport,
        ExportSink, ExportedAssets, Exporter,
    };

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
}
