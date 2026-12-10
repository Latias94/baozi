#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Owned 3D scene data, math, and structural validation.
//!
//! Build and edit a [`Scene`] using its entity arenas and typed IDs. Declare the
//! coordinate and unit conventions with [`SceneSpace`], then use [`Scene::validate`]
//! to check the edited scene or [`Scene::into_validated`] to obtain a read-only wrapper.
//! Use [`Scene::inspect_features`] to audit authored data and [`Scene::check_capabilities`]
//! to compare it with a consumer's feature whitelist.

mod animation;
mod attribute;
mod bytes;
mod camera;
mod control;
mod deform;
mod features;
mod id;
mod light;
mod material;
mod math;
mod mesh;
mod metadata;
mod node;
pub mod ortho_camera;
pub mod physics;
mod scene;
mod space;
mod texture;
mod validate;
pub mod vrm;

pub use animation::*;
pub use attribute::*;
pub use bytes::SharedBytes;
pub use camera::*;
pub use control::{CancellationToken, ProgressCounter};
pub use deform::*;
pub use features::*;
pub use id::*;
pub use light::*;
pub use material::*;
pub use math::*;
pub use mesh::*;
pub use metadata::*;
pub use node::*;
pub use physics::*;
pub use scene::*;
pub use space::*;
pub use texture::*;
pub use validate::{AttributeLengthError, ValidationError};
