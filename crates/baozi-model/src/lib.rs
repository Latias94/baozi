#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Headless pure-Rust procedural 3D modeling kernel and `Recipe` v1 compiler for Baozi scenes.

/// Current canonical `Recipe` schema version supported by this crate.
pub const RECIPE_SCHEMA_VERSION: u32 = 1;

/// Returns whether the optional manifold CSG backend is compiled into this crate.
#[must_use]
pub const fn has_csg_backend() -> bool {
    cfg!(feature = "csg")
}
