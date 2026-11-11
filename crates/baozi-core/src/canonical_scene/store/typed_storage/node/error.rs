//! Typed failures from authored forest compilation and actual node writes.

use std::error::Error;

use baozi_operation::CapacityPlanError;
use thiserror::Error;

use crate::entity::EntityNameError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum NodeAuthoringLimit {
    Nodes,
    Edges,
    Depth,
    SemanticCells,
    References,
    CanonicalBytes,
    Work,
    ScratchBytes,
}

#[derive(Debug, Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum NodeAuthoringSemanticError {
    #[error("the authored root list is absent")]
    RootsAbsent,
    #[error(
        "{authored_nodes} authored nodes plus the synthetic root exceed \
         the u32 canonical node domain"
    )]
    NodeDomainTooLarge { authored_nodes: usize },
    #[error("{limit:?} value {actual} exceeds limit {maximum}")]
    LimitExceeded {
        limit: NodeAuthoringLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("node authoring accounting overflowed for {dimension}")]
    AccountingOverflow { dimension: &'static str },
    #[error(
        "authored transform scalar count {scalar_count} exceeds the u32 canonical sequence domain"
    )]
    TransformDomainTooLarge { scalar_count: u64 },
    #[error(
        "root reference {root} at roots[{root_index}] is outside authored node count {node_count}"
    )]
    RootOutOfRange {
        root_index: usize,
        root: u32,
        node_count: usize,
    },
    #[error("root reference {root} repeats at roots[{duplicate_index}]")]
    DuplicateRoot { root: u32, duplicate_index: usize },
    #[error("declared root node {root} has parent {parent}")]
    RootHasParent { root: usize, parent: u32 },
    #[error("parentless node {node} is absent from the explicit root list")]
    MissingRoot { node: usize },
    #[error("parent reference {parent} on node {node} is outside authored node count {node_count}")]
    ParentOutOfRange {
        node: usize,
        parent: u32,
        node_count: usize,
    },
    #[error("node {node} references itself as parent")]
    SelfParent { node: usize },
    #[error("node {node} has an invalid display name: {cause}")]
    InvalidName {
        node: usize,
        #[source]
        cause: EntityNameError,
    },
    #[error("node parent graph contains a cycle through node {node}")]
    Cycle { node: usize },
    #[error(
        "child ordinal {ordinal} on node {node} exceeds parent {parent} child count {child_count}"
    )]
    ChildOrdinalOutOfRange {
        node: u32,
        parent: u32,
        ordinal: u32,
        child_count: u32,
    },
    #[error(
        "child ordinal {ordinal} on parent {parent} is assigned to both node {first} and node {duplicate}"
    )]
    DuplicateChildOrdinal {
        parent: u32,
        ordinal: u32,
        first: u32,
        duplicate: u32,
    },
    #[error("scratch capacity planning failed for {resource}: {cause}")]
    ScratchCapacity {
        resource: &'static str,
        #[source]
        cause: CapacityPlanError,
    },
    #[error("scratch allocation failed for {resource}")]
    ScratchAllocation { resource: &'static str },
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum NodeAuthoringFailure<E>
where
    E: Error + Send + Sync + 'static,
{
    #[error(transparent)]
    Semantic(#[from] NodeAuthoringSemanticError),
    #[error("node authoring validation control failed")]
    Control(#[source] E),
}
