#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Classic mesh importers for Baozi scenes.
//!
//! Enable `stl` for ASCII and binary STL, `obj` for Wavefront OBJ and MTL, or
//! `ply` for ASCII and binary PLY. All three features are enabled by default.
//! Register importers with a [`baozi_import::FormatRegistry`].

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
