//! Typed failures from profile descriptor measurement and actual writes.

use super::{CanonicalMetadataOwner, CanonicalProfileOwner};
use crate::canonical_scene::store::production::ProfileOwner;
use std::error::Error;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum ProfileAuthoringLimit {
    Edges,
    Entities,
    References,
    PayloadCells,
    MetadataEntries,
    MetadataBytes,
    MetadataKeyBytes,
    MetadataStringBytes,
    CanonicalBytes,
    Work,
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum ProfileOwnerCatalogError {
    #[error("profile owner catalog accounting overflowed")]
    AccountingOverflow,
}

#[derive(Debug, Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum ProfileAuthoringSemanticError {
    #[error("profile authoring count for {collection} exceeds the u32 canonical domain")]
    CountDomainTooLarge { collection: &'static str },
    #[error("{limit:?} value {actual} exceeds limit {maximum}")]
    LimitExceeded {
        limit: ProfileAuthoringLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("profile authoring accounting overflowed for {dimension}")]
    AccountingOverflow { dimension: &'static str },
    #[error(
        "source identity {source_index} references resource {resource} outside resource count {resource_count}"
    )]
    ResourceOutOfRange {
        source_index: usize,
        resource: u32,
        resource_count: u32,
    },
    #[error("profile owner {owner:?} is outside its actual domain")]
    OwnerOutOfRange { owner: ProfileOwner },
    #[error("profile owner {owner:?} has more than one direct source declaration")]
    DuplicateSourceOrigin { owner: CanonicalProfileOwner },
    #[error(
        "primitive {primitive} attribute {local} must declare its source on the attribute descriptor"
    )]
    AttributeSourceOriginInProfile { primitive: u32, local: u32 },
    #[error(
        "profile owner {owner:?} references source {source_index} outside source count {source_count}"
    )]
    SourceOriginOutOfRange {
        owner: CanonicalProfileOwner,
        source_index: u32,
        source_count: u32,
    },
    #[error("metadata entry {entry} contains a non-finite value")]
    MetadataNonFinite { entry: usize },
    #[error("metadata entries {first} and {duplicate} repeat one owner-local key")]
    DuplicateMetadataKey { first: usize, duplicate: usize },
    #[error(
        "metadata entry {entry} references source {source_index} outside source count {source_count}"
    )]
    MetadataSourceOutOfRange {
        entry: usize,
        source_index: u32,
        source_count: u32,
    },
    #[error(
        "metadata entry {entry} key must follow entry {previous} for canonical owner {owner:?}"
    )]
    MetadataKeyOrder {
        previous: usize,
        entry: usize,
        owner: CanonicalMetadataOwner,
    },
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum ProfileAuthoringFailure<E>
where
    E: Error + Send + Sync + 'static,
{
    #[error(transparent)]
    Semantic(#[from] ProfileAuthoringSemanticError),
    #[error("profile authoring validation control failed")]
    Control(#[source] E),
}
