#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! URDF and MJCF scene importers that share Baozi's bounded asset I/O.

#[cfg(any(feature = "urdf", feature = "mjcf"))]
mod build;
#[cfg(any(feature = "urdf", feature = "mjcf"))]
mod meshes;
#[cfg(any(feature = "urdf", feature = "mjcf"))]
mod numbers;
#[cfg(any(feature = "urdf", feature = "mjcf"))]
mod orientation;
#[cfg(any(feature = "urdf", feature = "mjcf"))]
mod physics;
#[cfg(any(feature = "urdf", feature = "mjcf"))]
mod primitives;
#[cfg(any(feature = "urdf", feature = "mjcf"))]
mod xml;

#[cfg(feature = "mjcf")]
pub mod mjcf;
#[cfg(feature = "urdf")]
pub mod urdf;

#[cfg(feature = "mjcf")]
pub use mjcf::{MjcfGeometryMode, MjcfImporter, MjcfOptions};
#[cfg(feature = "urdf")]
pub use urdf::{UrdfGeometryMode, UrdfImporter, UrdfOptions};

#[cfg(any(feature = "urdf", feature = "mjcf"))]
use build::{Build, copy_text, invalid, push};
#[cfg(any(feature = "urdf", feature = "mjcf"))]
use meshes::MeshTransform;
