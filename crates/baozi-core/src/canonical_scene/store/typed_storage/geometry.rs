//! Checked geometry construction and primitive storage.

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod error;
#[cfg(test)]
pub(in crate::canonical_scene::store) mod fixtures;
mod primitives;

pub(in crate::canonical_scene::store) use primitives::{
    PrimitiveTable, PrimitiveTableBuilder, PrimitiveTableStats,
};
