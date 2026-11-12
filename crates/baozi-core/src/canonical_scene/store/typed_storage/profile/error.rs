//! Typed failures from profile descriptor measurement and actual writes.

use super::{CanonicalMetadataOwner, CanonicalProfileOwner};
use crate::canonical_scene::store::production::ProfileOwner;
use baozi_operation::CapacityPlanError;
use std::error::Error;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum ProfileAuthoringLimit {
    Edges,
    Depth,
    Entities,
    References,
    PayloadCells,
    MetadataEntries,
    MetadataBytes,
    MetadataKeyBytes,
    MetadataStringBytes,
    CanonicalBytes,
    Work,
    ScratchBytes,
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
    #[error(
        "source provenance node {node} references source identity {source_index} outside source count {source_count}"
    )]
    SourceIdentityOutOfRange {
        node: u32,
        source_index: u32,
        source_count: u32,
    },
    #[error("provenance node {node} references parent {parent}, which is not before the child")]
    ParentNotBeforeChild { node: u32, parent: u32 },
    #[error("provenance node {node} repeats parent {parent}")]
    DuplicateParent { node: u32, parent: u32 },
    #[error("provenance node {node} parent {parent} is not in strictly increasing order")]
    ParentOrder { node: u32, parent: u32 },
    #[error("source provenance node {node} references non-source parent {parent}")]
    SourceParentNotSource { node: u32, parent: u32 },
    #[error("provenance operation {node} has {actual} evidence rows; maximum is {maximum}")]
    EvidenceLimitExceeded {
        node: u32,
        actual: usize,
        maximum: usize,
    },
    #[error("provenance operation {node} evidence is not strictly ordered at index {evidence}")]
    EvidenceOrder { node: u32, evidence: usize },
    #[error("profile owner {owner:?} is outside its actual domain")]
    OwnerOutOfRange { owner: ProfileOwner },
    #[error("profile owner {owner:?} has more than one provenance row")]
    DuplicateOwnerProvenance { owner: CanonicalProfileOwner },
    #[error("profile owner {owner:?} has no provenance row")]
    MissingOwnerProvenance { owner: CanonicalProfileOwner },
    #[error("profile owner {owner:?} has an empty provenance row")]
    EmptyOwnerProvenance { owner: CanonicalProfileOwner },
    #[error(
        "profile owner {owner:?} provenance attachment {current} must follow {previous} in strictly increasing order"
    )]
    OwnerProvenanceOrder {
        owner: CanonicalProfileOwner,
        previous: u32,
        current: u32,
    },
    #[error("{usage} references provenance {provenance} outside node count {provenance_count}")]
    ProvenanceOutOfRange {
        usage: &'static str,
        provenance: u32,
        provenance_count: u32,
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
    #[error("scratch capacity planning failed for {resource}: {cause}")]
    ScratchCapacity {
        resource: &'static str,
        #[source]
        cause: CapacityPlanError,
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
