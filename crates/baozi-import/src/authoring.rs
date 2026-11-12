//! Canonical Scene authoring values for custom format importers.
//!
//! These values describe canonical input without carrying storage, ledger, activation, or
//! publication authority. Submit a complete batch through [`crate::ParseContext::submit_complete`].
//! Static plugins can submit [`StaticSceneBuilder`] through
//! [`crate::ParseContext::submit`] without manufacturing source coverage for every owner.
//!
//! The vocabulary intentionally has no duplicate crate-root facade.
//!
//! ```compile_fail,E0432
//! use baozi_import::SceneAuthoringBatch;
//! ```

pub use baozi_core::__scene_integration::authoring::*;

pub(crate) mod completion;
pub(crate) mod static_scene;

pub use static_scene::StaticSceneBuilder;
