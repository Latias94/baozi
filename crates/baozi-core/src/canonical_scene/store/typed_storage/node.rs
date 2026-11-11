//! Actual ordered node construction, without detachable validation authority.

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod construction;
pub(in crate::canonical_scene::store) mod error;

pub(in crate::canonical_scene::store) use error::{
    NodeAuthoringFailure, NodeAuthoringLimit, NodeAuthoringSemanticError,
};

#[cfg(test)]
mod tests;
