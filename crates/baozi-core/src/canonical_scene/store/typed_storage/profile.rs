//! Real source payloads and sparse current-generation origin and metadata descriptors.

use super::{TableRange, TextRange};
use crate::canonical_scene::store::production::SessionOpaqueReason;
use crate::provenance::{ContentDigest, SourceObjectKind, StructuralSourceObjectLocator};
use std::num::NonZeroU32;

pub(in crate::canonical_scene::store) mod build;
pub(in crate::canonical_scene::store) mod construction;
pub(in crate::canonical_scene::store) mod edit_metadata;
pub(in crate::canonical_scene::store) mod error;
pub(in crate::canonical_scene::store) mod owner;

pub(in crate::canonical_scene::store) use error::{
    ProfileAuthoringFailure, ProfileAuthoringLimit, ProfileAuthoringSemanticError,
};
use owner::StoredMetadataOwner;
pub(in crate::canonical_scene::store) use owner::{
    CanonicalMetadataOwner, CanonicalProfileOwner, ProfileOwnerCatalog,
};

pub(in crate::canonical_scene::store) struct ProfileStorage {
    pub(in crate::canonical_scene::store) sources: SourcePayloads,
    pub(in crate::canonical_scene::store) state: ProfileState,
    pub(in crate::canonical_scene::store) metadata: MetadataPayloads,
}

/// Replacement descriptors and compacted payloads after a selected field deletion.
pub(in crate::canonical_scene::store) struct ProfileChanges {
    pub(in crate::canonical_scene::store) metadata_entries: Vec<StoredMetadataEntry>,
    pub(in crate::canonical_scene::store) metadata: MetadataPayloads,
}

pub(in crate::canonical_scene::store) struct SourcePayloads {
    pub(in crate::canonical_scene::store) resources: Vec<StoredResource>,
    pub(in crate::canonical_scene::store) sources: Vec<StoredSource>,
    pub(in crate::canonical_scene::store) text: String,
}

pub(in crate::canonical_scene::store) struct ProfileState {
    pub(in crate::canonical_scene::store) source_origins: Vec<StoredSourceOrigin>,
    pub(in crate::canonical_scene::store) metadata_entries: Vec<StoredMetadataEntry>,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredSourceOrigin {
    pub(in crate::canonical_scene::store) owner: CanonicalProfileOwner,
    pub(in crate::canonical_scene::store) source: u32,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) enum StoredResourceStability {
    Stable {
        owner: TextRange,
        schema: TextRange,
        version: NonZeroU32,
    },
    SessionOpaque(SessionOpaqueReason),
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredResource {
    pub(in crate::canonical_scene::store) identity: TextRange,
    pub(in crate::canonical_scene::store) stability: StoredResourceStability,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) enum StoredSourceLocator {
    Indexed {
        kind: SourceObjectKind,
        index: u64,
    },
    Namespaced {
        schema: TextRange,
        version: NonZeroU32,
        value: TextRange,
    },
    Structural(StructuralSourceObjectLocator),
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredSource {
    pub(in crate::canonical_scene::store) resource: u32,
    pub(in crate::canonical_scene::store) format: TextRange,
    pub(in crate::canonical_scene::store) locator: StoredSourceLocator,
    pub(in crate::canonical_scene::store) display_name: Option<TextRange>,
    pub(in crate::canonical_scene::store) content_digest: Option<ContentDigest>,
}

pub(in crate::canonical_scene::store) struct MetadataPayloads {
    pub(in crate::canonical_scene::store) text: String,
    pub(in crate::canonical_scene::store) bytes: Vec<u8>,
    pub(in crate::canonical_scene::store) bools: Vec<u8>,
    pub(in crate::canonical_scene::store) i64s: Vec<i64>,
    pub(in crate::canonical_scene::store) u64s: Vec<u64>,
    pub(in crate::canonical_scene::store) f64s: Vec<f64>,
    pub(in crate::canonical_scene::store) f32s: Vec<f32>,
}

impl MetadataPayloads {
    pub(in crate::canonical_scene::store) const fn empty() -> Self {
        Self {
            text: String::new(),
            bytes: Vec::new(),
            bools: Vec::new(),
            i64s: Vec::new(),
            u64s: Vec::new(),
            f64s: Vec::new(),
            f32s: Vec::new(),
        }
    }
}

/// Each variant fixes its scalar pool and its fixed arity or array element shape.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) enum StoredMetadataValue {
    Bool(TableRange<u8>),
    I64(TableRange<i64>),
    U64(TableRange<u64>),
    F64(TableRange<f64>),
    String(TextRange),
    Bytes {
        media_type: TextRange,
        payload: TableRange<u8>,
    },
    Vec2(TableRange<f32>),
    Vec3(TableRange<f32>),
    Vec4(TableRange<f32>),
    Color(TableRange<f32>),
    Mat4(TableRange<f32>),
    BoolArray(TableRange<u8>),
    I64Array(TableRange<i64>),
    U64Array(TableRange<u64>),
    F64Array(TableRange<f64>),
    Vec2Array(TableRange<f32>),
    Vec3Array(TableRange<f32>),
    Vec4Array(TableRange<f32>),
    ColorArray(TableRange<f32>),
    Mat4Array(TableRange<f32>),
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct StoredMetadataEntry {
    pub(in crate::canonical_scene::store) owner: StoredMetadataOwner,
    pub(in crate::canonical_scene::store) key: TextRange,
    pub(in crate::canonical_scene::store) value: StoredMetadataValue,
}
