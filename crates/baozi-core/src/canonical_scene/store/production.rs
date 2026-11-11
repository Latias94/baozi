//! Operation-bound node authoring for canonical store construction.

mod control;
pub(in crate::canonical_scene::store) mod input;
mod plan;
mod scene;

#[cfg(test)]
mod tests;

pub(super) use super::typed_storage::animation::error::AnimationAuthoringFailure;
pub(super) use super::typed_storage::animation::error::{
    AnimationAuthoringLimit, AnimationAuthoringSemanticError, AnimationRateKind,
    AnimationSamplePart,
};
pub(super) use super::typed_storage::appearance::construction::AppearanceConstruction;
pub(super) use super::typed_storage::appearance::error::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
};
pub(super) use super::typed_storage::geometry::error::{
    GeometryAuthoringFailure, GeometryAuthoringLimit, GeometryAuthoringSemanticError,
};
pub(super) use super::typed_storage::profile::error::{
    ProfileAuthoringFailure, ProfileAuthoringLimit, ProfileAuthoringSemanticError,
};
pub(super) use super::typed_storage::profile::owner::{
    CanonicalMetadataOwner, CanonicalProfileOwner, ProfileOwnerCatalog, ProfileOwnerCatalogError,
    ProfileOwnerCounts, ProfileOwnerLayout,
};
#[cfg(test)]
pub(super) use crate::animation::{
    AnimationExtrapolation, AnimationInterpolation, AnimationTimeDomain,
};
pub(super) use control::{CanonicalAuthoringControl, ScopedAuthoringControl};
#[cfg(test)]
pub(super) use input::NodeAuthoringBatch;
pub(super) use input::ProfileAuthoringBatch;
#[cfg(test)]
pub(super) use input::ResourceSnapshotAuthoring;
#[cfg(test)]
pub(super) use input::ResourceSnapshotAuthoringTable;
pub(super) use input::animation::AnimationTargetAuthoring;
pub(super) use input::animation::{
    AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring,
};
#[cfg(test)]
pub(super) use input::appearance::AppearanceAuthoringBatch;
#[cfg(test)]
pub(super) use input::appearance::{
    ImageAuthoring, ImageLocalId, MaterialAuthoring, MaterialBindingAuthoring, MaterialLocalId,
    SamplerAuthoring, SamplerLocalId, TextureAuthoring, TextureLocalId,
};
pub(super) use input::deformation::MorphDeltaPayloadAuthoring;
#[cfg(test)]
pub(super) use input::deformation::{
    DeformationAuthoringBatch, InfluenceAuthoring, InfluenceRowsAuthoring, LogicalMorphAuthoring,
    MeshInstanceDeformationAuthoring, MorphDeltaAuthoring, MorphTargetDefinitionAuthoring,
    MorphTargetIdentity, PrimitiveDeformationAuthoring, PrimitiveMorphTargetAuthoring,
    SkinAuthoring, SkinLocalId,
};
pub(super) use input::geometry::GeometryAuthoringBatch;
#[cfg(test)]
pub(super) use input::geometry::{
    AuthoringRange, GeometryAttributeAuthoring, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, LogicalMeshLocalId,
};
#[cfg(test)]
pub(super) use input::geometry::{GeometryAttributePayloadAuthoring, GeometryTopologyAuthoring};
pub(super) use input::lineage::ProfileOwner;
#[cfg(test)]
pub(super) use input::lineage::{
    LineageAuthoringBatch, ObservedResourceAuthoring, OwnerProvenanceAuthoring, ProvenanceLocalId,
    ProvenanceOperationAuthoring, ResourceIdentityLocalId, SourceIdentityAuthoring,
    SourceIdentityLocalId,
};
pub(super) use input::lineage::{
    ProvenanceNodeAuthoring, ResourceIdentityStability, SessionOpaqueReason,
};
#[cfg(test)]
pub(super) use input::lineage::{
    StableResourceIdentityFixture, classify_stable_resource_identity_fixture,
};
pub(super) use input::metadata::MetadataAuthoringOwner;
#[cfg(test)]
pub(super) use input::metadata::{MetadataAuthoringBatch, MetadataAuthoringEntry};
#[cfg(test)]
pub(super) use input::spatial::{CameraLocalId, LightLocalId, SpatialAuthoringBatch};
#[cfg(test)]
pub(super) use input::{NodeAuthoringNode, NodeLocalId, NodeParent};
pub(super) use input::{Presence, SceneAuthoringBatch};
pub(super) use plan::deformation::{
    DeformationAuthoringFailure, ValidatedDeformationBatch, validate_deformation_batch_with_control,
};
pub(super) use plan::deformation::{DeformationAuthoringLimit, DeformationAuthoringSemanticError};
pub(super) use plan::spatial::{
    SpatialAuthoringFailure, ValidatedSpatialBatch, validate_spatial_batch_with_control,
};
pub(super) use plan::spatial::{SpatialAuthoringLimit, SpatialAuthoringSemanticError};
pub(super) use plan::{NodeAuthoringFailure, ValidatedNodeBatch, validate_node_batch_with_control};
pub(super) use plan::{NodeAuthoringLimit, NodeAuthoringSemanticError};
pub(super) use scene::{
    SceneAuthoringAggregateError, SceneAuthoringAggregateLimit, SceneInputEnvelopeError,
    animation_limits_after_deformation, appearance_limits_after_nodes,
    deformation_limits_after_geometry, geometry_limits_after_appearance, node_limits_after_spatial,
    profile_limits_after_animation, validate_scene_aggregate, validate_scene_input_envelope,
};

pub(super) use scene::{
    SceneDomainMetrics, animation_metrics, appearance_metrics, deformation_metrics,
    geometry_metrics, node_metrics, profile_metrics, spatial_metrics,
};
