//! Canonical Scene authoring values for custom format importers.
//!
//! These values describe canonical input without carrying storage, ledger, activation, or
//! publication authority. Use [`SceneAuthoringBatch::from_nodes`] to start with a static source,
//! or assemble complete domain tables. Pass the batch to [`crate::ParseContext::submit`].
//!
//! The vocabulary intentionally has no duplicate crate-root facade.
//!
//! ```compile_fail,E0432
//! use baozi_import::SceneAuthoringBatch;
//! ```

pub use baozi_core::__scene_integration::authoring::*;

pub(crate) mod completion;
