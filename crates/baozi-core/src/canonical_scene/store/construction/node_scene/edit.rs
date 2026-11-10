//! Closed typed Scene edits. Construction and publication stay bound to the borrowed input.

use thiserror::Error;
mod graph;
mod plan;
mod profile;
#[cfg(test)]
mod tests;
pub(in crate::canonical_scene::store) mod transaction;

/// A stable, postprocess-safe projection of edit-planning failure.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum SceneEditCompileError {
    /// The request addressed an unavailable or foreign node.
    #[error("the Scene edit target is not valid for the input generation")]
    InvalidTarget,
    /// The sealed Scene could not be read through its semantic view.
    #[error("the validated Scene semantic view could not be read")]
    SemanticRead,
    /// The retained source did not satisfy the edit plan's invariants.
    #[error("the validated Scene cannot support the requested edit")]
    InvalidSource,
    /// A checked edit shape calculation overflowed.
    #[error("the Scene edit shape exceeded its checked bounds")]
    SizeOverflow,
}
