//! Actual ordered node construction, without detachable validation authority.

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod error;
mod measure;

pub(in crate::canonical_scene::store) use error::{
    NodeAuthoringFailure, NodeAuthoringLimit, NodeAuthoringSemanticError,
};

#[cfg(test)]
mod tests;
