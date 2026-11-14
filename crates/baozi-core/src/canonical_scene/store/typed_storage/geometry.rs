//! Checked geometry construction and remaining destination relations.

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod error;
#[cfg(test)]
pub(in crate::canonical_scene::store) mod fixtures;
mod primitives;
pub(in crate::canonical_scene::store) mod relations;

pub(in crate::canonical_scene::store) use primitives::PrimitiveTable;

pub(super) struct BuiltGeometry {
    pub(super) directory: Option<(super::GeometryDirectory, u64, u64)>,
    pub(super) fields: (super::GeometryFields, u64, u64),
}
