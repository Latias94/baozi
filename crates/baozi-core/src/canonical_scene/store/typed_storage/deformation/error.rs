//! Typed deformation authoring and checked-write failures.

use std::error::Error;

use thiserror::Error;

use crate::deform::{MorphDeltaSemantic, SkinMatrixSpace};
use crate::entity::EntityNameError;

use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum DeformationAuthoringLimit {
    Entities,
    Edges,
    References,
    SemanticCells,
    CanonicalBytes,
    Work,
}

#[derive(Debug, Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum DeformationAuthoringSemanticError {
    #[error("deformation authoring count for {collection} exceeds the u32 canonical domain")]
    CountDomainTooLarge { collection: &'static str },
    #[error("{limit:?} value {actual} exceeds limit {maximum}")]
    LimitExceeded {
        limit: DeformationAuthoringLimit,
        actual: u64,
        maximum: u64,
    },
    #[error("deformation authoring accounting overflowed for {dimension}")]
    AccountingOverflow { dimension: &'static str },
    #[error("deformation table {table} has {actual} rows; actual geometry requires {expected}")]
    GeometryTableCardinality {
        table: &'static str,
        expected: u32,
        actual: usize,
    },
    #[error("skin {skin} has an invalid name: {source}")]
    InvalidSkinName {
        skin: usize,
        #[source]
        source: EntityNameError,
    },
    #[error("logical mesh {logical_mesh} morph target {target} has an invalid name: {source}")]
    InvalidMorphTargetName {
        logical_mesh: usize,
        target: usize,
        #[source]
        source: EntityNameError,
    },
    #[error("skin {skin} uses a non-canonical matrix-space contract")]
    NonCanonicalSkinMatrixSpaces { skin: usize },
    #[error("skin {skin} has {joint_count} joints but {inverse_bind_count} inverse-bind matrices")]
    InverseBindCountMismatch {
        skin: usize,
        joint_count: usize,
        inverse_bind_count: usize,
    },
    #[error(
        "skin {skin} joint {joint} references node {node} beyond authored node count {node_count}"
    )]
    JointNodeOutOfRange {
        skin: usize,
        joint: usize,
        node: u32,
        node_count: usize,
    },
    #[error(
        "skin {skin} skeleton root references node {node} beyond authored node count {node_count}"
    )]
    SkeletonRootOutOfRange {
        skin: usize,
        node: u32,
        node_count: usize,
    },
    #[error("skin {skin} inverse-bind matrix {joint} contains a non-finite scalar")]
    NonFiniteInverseBind { skin: usize, joint: usize },
    #[error("skin {skin} inverse-bind matrix {joint} is not exactly affine")]
    NonAffineInverseBind { skin: usize, joint: usize },
    #[error("skin {skin} correction matrix contains a non-finite scalar")]
    NonFiniteSkinCorrection { skin: usize },
    #[error("skin {skin} correction matrix is not exactly affine")]
    NonAffineSkinCorrection { skin: usize },
    #[error(
        "skin {skin} correction maps {from:?} to {to:?}; canonical composition requires {expected_from:?} to {expected_to:?}"
    )]
    ContradictorySkinCorrectionSpaces {
        skin: usize,
        from: SkinMatrixSpace,
        to: SkinMatrixSpace,
        expected_from: SkinMatrixSpace,
        expected_to: SkinMatrixSpace,
    },
    #[error(
        "logical mesh {logical_mesh} definition range starts at {actual}; expected contiguous offset {expected}"
    )]
    MorphDefinitionRangeOrder {
        logical_mesh: usize,
        expected: u32,
        actual: u32,
    },
    #[error(
        "logical mesh {logical_mesh} definition range [{offset}, {end}) exceeds definition count {definition_count}"
    )]
    MorphDefinitionRangeOutOfRange {
        logical_mesh: usize,
        offset: u32,
        end: u64,
        definition_count: u32,
    },
    #[error("logical morph ranges own {owned} definitions; the batch contains {definition_count}")]
    UnownedMorphDefinitions { owned: u32, definition_count: u32 },
    #[error(
        "logical mesh {logical_mesh} owns {definition_count} morph definitions but has {default_count} default weights"
    )]
    LogicalMorphWidthMismatch {
        logical_mesh: usize,
        definition_count: u32,
        default_count: usize,
    },
    #[error(
        "logical mesh {logical_mesh} repeats morph target identity {identity} at target {target}"
    )]
    DuplicateMorphTargetIdentity {
        logical_mesh: usize,
        target: usize,
        identity: u32,
    },
    #[error(
        "logical mesh {logical_mesh} morph target {target} identity {identity} exceeds target width {target_count}"
    )]
    MorphTargetIdentityOutOfRange {
        logical_mesh: usize,
        target: usize,
        identity: u32,
        target_count: u32,
    },
    #[error("logical mesh {logical_mesh} default morph weight {target} is non-finite")]
    NonFiniteDefaultMorphWeight { logical_mesh: usize, target: usize },
    #[error(
        "primitive {primitive} exposes {actual} morph targets; logical mesh requires {expected}"
    )]
    PrimitiveMorphTargetCountMismatch {
        primitive: usize,
        expected: u32,
        actual: usize,
    },
    #[error(
        "primitive {primitive} influence offsets contain {actual} entries; vertex count requires {expected}"
    )]
    InfluenceOffsetCountMismatch {
        primitive: usize,
        expected: u64,
        actual: usize,
    },
    #[error("primitive {primitive} first influence offset is {actual}; expected zero")]
    InfluenceFirstOffset { primitive: usize, actual: u32 },
    #[error(
        "primitive {primitive} influence offset {offset} at position {position} exceeds influence count {influence_count}"
    )]
    InfluenceOffsetOutOfRange {
        primitive: usize,
        position: usize,
        offset: u32,
        influence_count: u32,
    },
    #[error(
        "primitive {primitive} influence offsets decrease at position {position}: {previous} to {current}"
    )]
    InfluenceOffsetOrder {
        primitive: usize,
        position: usize,
        previous: u32,
        current: u32,
    },
    #[error("primitive {primitive} final influence offset is {actual}; expected {expected}")]
    InfluenceFinalOffset {
        primitive: usize,
        expected: u32,
        actual: u32,
    },
    #[error("primitive {primitive} influence {influence} has a non-finite weight")]
    NonFiniteInfluenceWeight { primitive: usize, influence: usize },
    #[error("primitive {primitive} influence {influence} has a negative weight")]
    NegativeInfluenceWeight { primitive: usize, influence: usize },
    #[error("primitive {primitive} vertex {vertex} repeats source order {source_order}")]
    DuplicateInfluenceSourceOrder {
        primitive: usize,
        vertex: u32,
        source_order: u32,
    },
    #[error(
        "primitive {primitive} vertex {vertex} influence {influence} has source order {source_order}; row width is {row_width}"
    )]
    InfluenceSourceOrderOutOfRange {
        primitive: usize,
        vertex: u32,
        influence: usize,
        source_order: u32,
        row_width: u32,
    },
    #[error("primitive {primitive} morph target {target} repeats {semantic:?} at delta {delta}")]
    DuplicateMorphSemantic {
        primitive: usize,
        target: usize,
        delta: usize,
        semantic: MorphDeltaSemantic,
    },
    #[error(
        "primitive {primitive} morph target {target} delta {delta} is not in Position, Normal, Tangent order"
    )]
    MorphSemanticOrder {
        primitive: usize,
        target: usize,
        delta: usize,
    },
    #[error(
        "primitive {primitive} morph target {target} {semantic:?} dense delta has {actual} scalars; expected {expected}"
    )]
    DenseMorphScalarCount {
        primitive: usize,
        target: usize,
        semantic: MorphDeltaSemantic,
        expected: u64,
        actual: usize,
    },
    #[error(
        "primitive {primitive} morph target {target} {semantic:?} sparse logical count {actual} differs from vertex count {expected}"
    )]
    SparseMorphLogicalCount {
        primitive: usize,
        target: usize,
        semantic: MorphDeltaSemantic,
        expected: u32,
        actual: u32,
    },
    #[error(
        "primitive {primitive} morph target {target} {semantic:?} sparse delta has {actual} scalars for {index_count} indices"
    )]
    SparseMorphScalarCount {
        primitive: usize,
        target: usize,
        semantic: MorphDeltaSemantic,
        index_count: usize,
        actual: usize,
    },
    #[error(
        "primitive {primitive} morph target {target} {semantic:?} sparse index {index} at element {element} exceeds logical count {logical_count}"
    )]
    SparseMorphIndexOutOfRange {
        primitive: usize,
        target: usize,
        semantic: MorphDeltaSemantic,
        element: usize,
        index: u32,
        logical_count: u32,
    },
    #[error(
        "primitive {primitive} morph target {target} {semantic:?} sparse indices are not strictly increasing at element {element}"
    )]
    SparseMorphIndexOrder {
        primitive: usize,
        target: usize,
        semantic: MorphDeltaSemantic,
        element: usize,
    },
    #[error(
        "primitive {primitive} morph target {target} {semantic:?} delta scalar {scalar} is non-finite"
    )]
    NonFiniteMorphDelta {
        primitive: usize,
        target: usize,
        semantic: MorphDeltaSemantic,
        scalar: usize,
    },
    #[error("mesh instance {instance} references skin {skin} beyond skin count {skin_count}")]
    InstanceSkinOutOfRange {
        instance: usize,
        skin: u32,
        skin_count: u32,
    },
    #[error(
        "mesh instance {instance} morph override has width {actual}; logical mesh requires {expected}"
    )]
    InstanceMorphWidth {
        instance: usize,
        expected: u32,
        actual: usize,
    },
    #[error("mesh instance {instance} morph override weight {target} is non-finite")]
    NonFiniteInstanceMorphWeight { instance: usize, target: usize },
    #[error(
        "mesh instance {instance} selects skin {skin} with {joint_count} joints, but logical mesh {logical_mesh} primitive {primitive} influence {influence} uses palette joint {palette_joint}"
    )]
    PaletteJointOutOfRange {
        instance: usize,
        logical_mesh: u32,
        skin: u32,
        joint_count: u32,
        primitive: u32,
        influence: u32,
        palette_joint: u32,
    },
    #[error(
        "primitive {primitive} morph target {target} delta {delta} requires missing base {semantic:?}"
    )]
    MorphBaseAttributeMissing {
        primitive: usize,
        target: usize,
        delta: usize,
        semantic: MorphDeltaSemantic,
    },
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum DeformationAuthoringFailure<E>
where
    E: Error + Send + Sync + 'static,
{
    #[error(transparent)]
    Semantic(#[from] DeformationAuthoringSemanticError),
    #[error("deformation authoring construction control failed")]
    Control(#[source] E),
}

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum DeformationStorageBuildError<E> {
    Storage(TypedStorageBuildError<E>),
    Semantic(DeformationAuthoringSemanticError),
}

impl<E> From<TypedStorageBuildError<E>> for DeformationStorageBuildError<E> {
    fn from(error: TypedStorageBuildError<E>) -> Self {
        Self::Storage(error)
    }
}

impl<E> From<DeformationAuthoringSemanticError> for DeformationStorageBuildError<E> {
    fn from(error: DeformationAuthoringSemanticError) -> Self {
        Self::Semantic(error)
    }
}

pub(in crate::canonical_scene::store) type DeformationBuildResult<T, E> =
    Result<T, DeformationStorageBuildError<E>>;
