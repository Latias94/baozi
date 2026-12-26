#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Pure-Rust 3D asset preprocessing, procedural modeling, SimReady physics, and diagnostics.
//!
//! `baozi` loads 3D assets and `.bzi 1` / Recipe v1 procedural models into an owned, validated
//! [`Scene`] IR, conditions geometry and textures through composable [`Pipeline`] passes
//! (including [`GenerateLightmapUv`] and [`BatchMaterials`]), evaluates animation and physics
//! audits, and exports to glTF/GLB, OpenUSD (`UsdPhysics` / `UsdSkel`), URDF, MJCF, 3MF, OBJ/MTL,
//! PLY, and STL.

pub mod formats;
mod import_report;
mod importer;
#[cfg(all(feature = "model", feature = "postprocess"))]
pub mod model_cleanup;
#[cfg(feature = "session")]
pub mod session;

pub use baozi_core as scene;
pub use baozi_core::physics;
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
    Diagnostic, FormatProbe, ImageLoadPolicy, ImportError, ImportErrorKind, ImportLimits,
    ImportMode, ImportOption, ImportOptions, IoError, MemoryAssetIo, ObservedAsset, PathError,
    ProbeConfidence, ProgressEvent, SceneSummary, Severity, SourceLocation,
};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use baozi_import::{ExternalRefPolicy, FsAssetIo};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
pub use baozi_import::{ThreadPool, ThreadPoolBuilder};
#[cfg(feature = "model")]
pub use baozi_model as model;
#[cfg(feature = "postprocess")]
pub use baozi_postprocess as postprocess;
#[cfg(feature = "postprocess")]
pub use baozi_postprocess::{
    BakeEulerRotations, BatchMaterials, ClipSelector, ClipSplitSpec, GenerateLightmapUv,
    IntermediateJointPolicy, NormalizeVrm, PassContext, PassStage, Pipeline, PostProcessError,
    PostProcessErrorKind, PostProcessFlags, ReorderSkinMeshSplit, ReorderSkinPalette,
    ReorderSkinPaletteReport, SanitizeAnimations, SplitAnimationClips,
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
    feature = "export-urdf",
    feature = "export-mjcf",
))]
pub mod export;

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
pub use export::{
    ExportError, ExportErrorKind, ExportMode, ExportOption, ExportOptions, ExportReport,
    ExportSink, ExportedAssets, Exporter, export_bytes,
};

#[cfg(all(
    feature = "fs",
    not(target_family = "wasm"),
    any(
        feature = "export-gltf",
        feature = "export-stl",
        feature = "export-obj",
        feature = "export-ply",
        feature = "export-3mf",
        feature = "export-usd",
        feature = "export-urdf",
        feature = "export-mjcf",
    ),
))]
pub use export::export_file;
