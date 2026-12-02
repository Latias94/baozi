#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Classic mesh importers for Baozi scenes.
//!
//! Enable `stl` for ASCII and binary STL, `obj` for Wavefront OBJ and MTL, or
//! `ply` for ASCII and binary PLY. All three features are enabled by default.
//! Register importers with a [`baozi_import::FormatRegistry`].
//!
//! ```
//! # #[cfg(feature = "obj")]
//! # {
//! use baozi_format_mesh::ObjImporter;
//! use baozi_import::{FormatRegistry, Importer};
//!
//! let mut formats = FormatRegistry::new();
//! formats.register(ObjImporter)?;
//! let report = Importer::new(formats)
//!     .read_bytes("triangle.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
//! assert_eq!(report.scene.meshes.len(), 1);
//! # }
//! # Ok::<(), baozi_import::ImportError>(())
//! ```

#[cfg(any(feature = "obj", feature = "ply", feature = "stl"))]
mod geometry_budget;

#[cfg(feature = "obj")]
pub mod obj;
#[cfg(feature = "ply")]
pub mod ply;
#[cfg(feature = "stl")]
pub mod stl;

#[cfg(feature = "obj")]
pub use obj::{ObjImporter, ObjMaterialOptions, ObjOptions};
#[cfg(feature = "ply")]
pub use ply::{PlyImporter, PlyOptions};
#[cfg(feature = "stl")]
pub use stl::StlImporter;
