//! Authority-free canonical Scene authoring vocabulary.

pub use super::super::production::input::animation::{
    AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationCurveAuthoring, AnimationTargetAuthoring,
};
pub use super::super::production::input::appearance::{
    AppearanceAuthoringBatch, ImageAuthoring, ImageLocalId, MaterialAuthoring,
    MaterialBindingAuthoring, MaterialLocalId, SamplerAuthoring, SamplerLocalId, TextureAuthoring,
    TextureLocalId,
};
pub use super::super::production::input::deformation::{
    DeformationAuthoringBatch, InfluenceAuthoring, InfluenceRowsAuthoring, LogicalMorphAuthoring,
    MeshInstanceDeformationAuthoring, MorphDeltaAuthoring, MorphDeltaPayloadAuthoring,
    MorphTargetDefinitionAuthoring, MorphTargetIdentity, PrimitiveDeformationAuthoring,
    PrimitiveMorphTargetAuthoring, SkinAuthoring, SkinLocalId,
};
pub use super::super::production::input::geometry::{
    AuthoringRange, GeometryAttributeAuthoring, GeometryAttributeLocalId, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, GeometryValueSource, LogicalMeshLocalId,
};
pub use super::super::production::input::metadata::{
    MetadataAuthoringBatch, MetadataAuthoringEntry,
};
pub use super::super::production::input::source::{
    ObservedResourceAuthoring, ProfileOwner, ResourceIdentityLocalId, SessionOpaqueReason,
    SourceIdentityAuthoring, SourceIdentityLocalId, SourceOriginAuthoring,
};
pub use super::super::production::input::spatial::{
    CameraLocalId, LightLocalId, SpatialAuthoringBatch,
};
pub use super::super::production::input::{
    NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, NodeParent, Presence,
    ProfileAuthoringBatch, SceneAuthoringBatch,
};
pub use crate::animation::{
    AnimationCurveKind, AnimationExtrapolation, AnimationInterpolation, AnimationTimeDomain,
};
pub use crate::appearance::{
    AlphaMode, AppearanceBuildError, ClearcoatFactors, ColorInterpretation, EmissionFactors,
    LegacyMaterialFactors, MaterialAssignment, MaterialFactorError, MaterialFactorField,
    MaterialFactors, PbrMetallicRoughnessFactors, PbrSpecularGlossinessFactors, ShadingModel,
    SheenFactors, TextureBlendOperation, TextureChannel, TextureChannelSwizzle, TextureRole,
    TextureSourceKey, TextureStrength, TextureTransform, ThicknessFactors, TransmissionFactors,
};
pub use crate::attribute::{
    AttributeDomain, AttributeSemantic, CustomAttributeSemantic, TangentBasisConvention,
    TangentConventionField, TangentConventions, TangentConventionsValidationError,
    TangentHandednessEncoding, TangentSchemaBindingError,
};
pub use crate::deform::{MorphDeltaSemantic, SkinMatrixSpaces};
pub use crate::entity::{
    AuthoredTransform, CameraProjection, CameraProjectionError, EntityName, LightDefinition,
    LightEmissionError, LightKind, MAX_ENTITY_NAME_BYTES,
};
pub use crate::extension::{ExtensionMediaType, ExtensionSchemaId, ExtensionValueRef};
pub use crate::image::{MipmapFilter, SamplerState, TexelFilter, TextureAddressMode};
pub use crate::math::{Color, Mat4, Quat, Vec2, Vec3};
pub use crate::namespaced::NamespacedName;
pub use crate::provenance::{
    ContentDigest, DIGEST_LEN, DigestAlgorithm, MAX_RESOURCE_IDENTITY_LEN, ResourceIdentity,
    ResourceIdentityError, SourceDisplayName, SourceLocatorValue, SourceObjectKind,
    SourceObjectLocator, StructuralSourceObjectLocator,
};
pub use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpace, UvOrigin};
pub use crate::{FormatId, LocalAxes, LocalAxesError, LocalAxis};
