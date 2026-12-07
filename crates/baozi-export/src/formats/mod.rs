//! Built-in mesh and robotics exporters and their typed [`ExportOptions`](crate::ExportOptions).

/// MuJoCo XML robot descriptions and companion meshes.
#[cfg(feature = "format-mjcf")]
pub mod mjcf;
#[cfg(feature = "format-obj")]
pub mod obj;
/// PLY geometry and attributes.
#[cfg(feature = "format-ply")]
pub mod ply;
#[cfg(any(feature = "format-urdf", feature = "format-mjcf"))]
mod robotics;
/// STL triangle surfaces.
#[cfg(feature = "format-stl")]
pub mod stl;
/// Unified Robot Description Format and companion meshes.
#[cfg(feature = "format-urdf")]
pub mod urdf;

#[cfg(feature = "format-mjcf")]
pub use mjcf::MjcfExporter;
#[cfg(feature = "format-obj")]
pub use obj::ObjExporter;
#[cfg(feature = "format-ply")]
pub use ply::{PlyEncoding, PlyExporter};
#[cfg(feature = "format-stl")]
pub use stl::{StlEncoding, StlExporter};
#[cfg(feature = "format-urdf")]
pub use urdf::UrdfExporter;
