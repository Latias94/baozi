//! Typed geometry authoring failures shared by checked construction and relations.

use std::error::Error;

use thiserror::Error;

use crate::attribute::{AttributeDomain, TangentConventionsValidationError};
use crate::geometry::TopologyKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum GeometryAuthoringLimit {
    Entities,
    Edges,
    References,
    SemanticCells,
    ScratchBytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(in crate::canonical_scene::store) enum GeometryAuthoringSemanticError {
    #[error("geometry authoring count for {collection} exceeds the u32 canonical domain")]
    CountDomainTooLarge { collection: &'static str },
    #[error("{limit:?} value {actual} exceeds limit {maximum}")]
    LimitExceeded {
        limit: GeometryAuthoringLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("geometry authoring accounting overflowed for {dimension}")]
    AccountingOverflow { dimension: &'static str },
    #[error("logical mesh {logical_mesh} has an invalid entity name")]
    InvalidLogicalMeshName {
        logical_mesh: usize,
        #[source]
        source: crate::entity::EntityNameError,
    },
    #[error("logical mesh {logical_mesh} owns an empty primitive range")]
    EmptyLogicalMesh { logical_mesh: usize },
    #[error(
        "logical mesh {logical_mesh} primitive range starts at {actual}; canonical owner coverage expected {expected}"
    )]
    LogicalMeshRangeOrder {
        logical_mesh: usize,
        expected: u32,
        actual: u32,
    },
    #[error(
        "logical mesh {logical_mesh} primitive range exceeds primitive count {primitive_count}"
    )]
    LogicalMeshRangeOutOfBounds {
        logical_mesh: usize,
        primitive_count: usize,
    },
    #[error("flat primitive table has {unowned} rows without exactly one logical mesh owner")]
    UnownedPrimitives { unowned: usize },
    #[error(
        "primitive {primitive} attribute range starts at {actual}; canonical owner coverage expected {expected}"
    )]
    PrimitiveAttributeRangeOrder {
        primitive: usize,
        expected: u32,
        actual: u32,
    },
    #[error("primitive {primitive} attribute range exceeds attribute count {attribute_count}")]
    PrimitiveAttributeRangeOutOfBounds {
        primitive: usize,
        attribute_count: usize,
    },
    #[error("flat attribute table has {unowned} rows without exactly one primitive owner")]
    UnownedAttributes { unowned: usize },
    #[error("attribute {attribute} shared target {target} must be an earlier direct definition")]
    AttributeReference { attribute: usize, target: u32 },
    #[error("attribute {attribute} owned backing has already been consumed")]
    AttributeBackingConsumed { attribute: usize },
    #[error("primitive {primitive} has no POSITION attribute for {vertex_count} vertices")]
    MissingPosition { primitive: usize, vertex_count: u32 },
    #[error("primitive {primitive} attribute {attribute} repeats an earlier canonical key")]
    DuplicateAttributeKey { primitive: usize, attribute: usize },
    #[error("primitive {primitive} attributes are not in canonical key order at {attribute}")]
    AttributeOrder { primitive: usize, attribute: usize },
    #[error("attribute {attribute} has zero lanes")]
    ZeroAttributeLanes { attribute: usize },
    #[error(
        "primitive {primitive} attribute {local} source origin {source_index} exceeds source identity count {source_count}"
    )]
    SourceOriginOutOfRange {
        primitive: usize,
        local: usize,
        source_index: u32,
        source_count: u32,
    },
    #[error("attribute {attribute} scalar count is not divisible by lane count {lanes}")]
    AttributeScalarShape { attribute: usize, lanes: u8 },
    #[error(
        "attribute {attribute} source at scalar {scalar_offset} returned {actual} scalars; requested {expected}"
    )]
    AttributeSourceCount {
        attribute: usize,
        scalar_offset: usize,
        expected: usize,
        actual: usize,
    },
    #[error(
        "primitive {primitive} index source at scalar {scalar_offset} returned {actual} indices; requested {expected}"
    )]
    IndexSourceCount {
        primitive: usize,
        scalar_offset: usize,
        expected: usize,
        actual: usize,
    },
    #[error("attribute {attribute} uses unsupported built-in domain or scalar format")]
    AttributeSchema { attribute: usize },
    #[error("attribute {attribute} has invalid tangent conventions: {source}")]
    TangentConventions {
        attribute: usize,
        #[source]
        source: TangentConventionsValidationError,
    },
    #[error("attribute {attribute} has non-finite floating-point source value at scalar {scalar}")]
    NonFiniteAttributeValue { attribute: usize, scalar: usize },
    #[error("attribute {attribute} source projection is valid only for the Corner domain")]
    SourceProjectionDomain { attribute: usize },
    #[error(
        "attribute {attribute} source projection has {actual} indices; expected domain cardinality {expected}"
    )]
    SourceProjectionCardinality {
        attribute: usize,
        expected: u32,
        actual: usize,
    },
    #[error(
        "attribute {attribute} source projection index {index} at element {element} exceeds source count {source_count}"
    )]
    SourceProjectionOutOfRange {
        attribute: usize,
        element: usize,
        index: u32,
        source_count: u32,
    },
    #[error(
        "attribute {attribute} has canonical element count {actual}; {domain:?} requires {expected}"
    )]
    AttributeCardinality {
        attribute: usize,
        domain: AttributeDomain,
        expected: u32,
        actual: u32,
    },
    #[error("sparse attribute {attribute} default has {actual} scalars; expected {lanes}")]
    SparseDefaultShape {
        attribute: usize,
        lanes: u8,
        actual: usize,
    },
    #[error(
        "sparse attribute {attribute} has {value_elements} explicit values for {index_count} indices"
    )]
    SparseValueCount {
        attribute: usize,
        index_count: usize,
        value_elements: usize,
    },
    #[error(
        "sparse attribute {attribute} index {index} at element {element} is outside logical count {logical_count}"
    )]
    SparseIndexOutOfRange {
        attribute: usize,
        element: usize,
        index: u32,
        logical_count: u32,
    },
    #[error(
        "sparse attribute {attribute} indices are not strictly increasing at element {element}"
    )]
    SparseIndexOrder { attribute: usize, element: usize },
    #[error(
        "primitive {primitive} index {index} at corner {corner} exceeds vertex count {vertex_count}"
    )]
    VertexIndexOutOfRange {
        primitive: usize,
        corner: usize,
        index: u32,
        vertex_count: u32,
    },
    #[error(
        "primitive {primitive} {topology:?} corner count {corner_count} is not divisible by {corners_per_face}"
    )]
    ListCornerCount {
        primitive: usize,
        topology: TopologyKind,
        corner_count: u32,
        corners_per_face: u32,
    },
    #[error("primitive {primitive} polygon face {face} has {corner_count} corners")]
    PolygonFaceTooSmall {
        primitive: usize,
        face: usize,
        corner_count: u32,
    },
    #[error("primitive {primitive} polygon corner count overflowed at face {face}")]
    PolygonCornerCountOverflow { primitive: usize, face: usize },
    #[error(
        "primitive {primitive} polygon boundaries contain {boundary_corners} corners; index stream contains {corner_count}"
    )]
    PolygonCornerCountMismatch {
        primitive: usize,
        boundary_corners: u32,
        corner_count: u32,
    },
    #[error(
        "primitive {primitive} material {material} exceeds appearance material count {appearance_material_count}"
    )]
    MaterialOutOfRange {
        primitive: usize,
        material: u32,
        appearance_material_count: u32,
    },
    #[error("mesh instance {instance} owner node {owner} exceeds authored node count {node_count}")]
    InstanceOwnerOutOfRange {
        instance: usize,
        owner: u32,
        node_count: usize,
    },
    #[error(
        "mesh instance {instance} logical mesh {logical_mesh} exceeds logical mesh count {logical_mesh_count}"
    )]
    InstanceMeshOutOfRange {
        instance: usize,
        logical_mesh: u32,
        logical_mesh_count: usize,
    },
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum GeometryAuthoringFailure<E>
where
    E: Error + Send + Sync + 'static,
{
    #[error(transparent)]
    Semantic(#[from] GeometryAuthoringSemanticError),
    #[error("geometry authoring validation control failed")]
    Control(#[source] E),
}
