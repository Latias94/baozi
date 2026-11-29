//! Built-in export plugins and their typed [`ExportOptions`](crate::ExportOptions).

#[cfg(feature = "format-gltf")]
pub mod gltf;
#[cfg(feature = "format-obj")]
pub mod obj;
/// PLY geometry and attributes.
#[cfg(feature = "format-ply")]
pub mod ply;
/// STL triangle surfaces.
#[cfg(feature = "format-stl")]
pub mod stl;
#[cfg(feature = "format-3mf")]
pub mod threemf;
#[cfg(feature = "format-usd")]
pub mod usd;

#[cfg(feature = "format-gltf")]
pub use gltf::{
    GltfBuffer, GltfCompression, GltfExportExtension, GltfExportExtensionContext,
    GltfExportExtensions, GltfExporter, GltfExtensionTarget, GltfImageStorage,
};
#[cfg(feature = "format-obj")]
pub use obj::ObjExporter;
#[cfg(feature = "format-ply")]
pub use ply::{PlyEncoding, PlyExporter};
#[cfg(feature = "format-stl")]
pub use stl::{StlEncoding, StlExporter};
#[cfg(feature = "format-3mf")]
pub use threemf::ThreeMfExporter;
#[cfg(feature = "format-usd")]
pub use usd::{UsdEncoding, UsdExporter, UsdOptions};
