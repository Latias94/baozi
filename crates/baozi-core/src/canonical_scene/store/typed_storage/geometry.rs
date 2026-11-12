//! Checked geometry construction and remaining destination relations.

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod error;
mod primitives;
pub(in crate::canonical_scene::store) mod relations;

pub(in crate::canonical_scene::store) use primitives::PrimitiveTable;
