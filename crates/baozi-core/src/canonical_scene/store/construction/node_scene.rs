use super::super::production::{
    AnimationAuthoringFailure, AppearanceAuthoringFailure, DeformationAuthoringFailure,
    GeometryAuthoringFailure, NodeAuthoringFailure, ProfileAuthoringFailure,
    ProfileOwnerCatalogError, SceneAuthoringAggregateError, SpatialAuthoringFailure,
};
use super::super::typed_storage::SceneTables;
use super::super::validation::NodeSceneValidationProof;
use crate::identity::SceneGenerationId;
use baozi_operation::__retained_store_integration::authority::StoreOutputLineage;
use baozi_operation::{StorePlanError, StoreRuntimeError};
use thiserror::Error;

pub(in crate::canonical_scene::store) mod appearance;
pub(crate) mod edit;
mod geometry;
mod materialization;
pub(in crate::canonical_scene::store) use materialization::NodeSceneConstruction;
pub use materialization::SceneConstructionRejection;
mod profile;
mod publication;
pub use publication::{SceneCandidate, SceneDirectCompletion};
mod scratch;
pub(in crate::canonical_scene::store) use scratch::{
    NodeSceneCentralValidationPlan, NodeSceneMeteredValidationScratch,
};
pub(in crate::canonical_scene::store) mod semantic;
pub(in crate::canonical_scene::store) mod snapshot;
#[cfg(test)]
mod test_support;
#[cfg(test)]
pub(in crate::canonical_scene::store) use test_support::{
    NodeSceneConstructionTerminal, NodeSceneDraftBuild, NodeSceneFailure, NodeSceneSuccessParts,
    NodeSceneTestTransaction, NodeSceneValidationTestControl, PendingNodeSceneDraft,
    PreparedNodeSceneFailure, SceneParseOutcome, central_validation_fixture_for_test,
    replace_scene_proof_for_test, revalidate_scene_for_test,
};
#[cfg(test)]
mod tests;
mod view;

const NODE_SCENE_BUILD_INVARIANT_CODE: u32 = 0x5343_1001;
const NODE_SCENE_STORAGE_REJECTION_CODE: u32 = 0x5343_1005;
const NODE_SCENE_NODE_AUTHORING_REJECTION_CODE: u32 = 0x5343_1101;
const NODE_SCENE_APPEARANCE_AUTHORING_REJECTION_CODE: u32 = 0x5343_1102;
const NODE_SCENE_GEOMETRY_AUTHORING_REJECTION_CODE: u32 = 0x5343_1103;
const NODE_SCENE_DEFORMATION_AUTHORING_REJECTION_CODE: u32 = 0x5343_1104;
const NODE_SCENE_ANIMATION_AUTHORING_REJECTION_CODE: u32 = 0x5343_1105;
const NODE_SCENE_AGGREGATE_AUTHORING_REJECTION_CODE: u32 = 0x5343_1106;
const NODE_SCENE_SPATIAL_AUTHORING_REJECTION_CODE: u32 = 0x5343_1107;
const NODE_SCENE_PROFILE_AUTHORING_REJECTION_CODE: u32 = 0x5343_1108;
const NODE_SCENE_PROFILE_OWNER_CATALOG_REJECTION_CODE: u32 = 0x5343_1109;
const NODE_SCENE_PLANNING_REJECTION_CODE: u32 = 0x5343_110a;

#[cfg(test)]
#[derive(Clone, Copy)]
struct NodeSceneBuildFaults {
    alter_first_authored_transform: bool,
    spatial: Option<test_support::SpatialBuildFault>,
    deformation: Option<test_support::DeformationBuildFault>,
    panic_central_validator: bool,
}

#[cfg(test)]
impl NodeSceneBuildFaults {
    const fn none() -> Self {
        Self {
            alter_first_authored_transform: false,
            spatial: None,
            deformation: None,
            panic_central_validator: false,
        }
    }

    const fn altered_authored_transform() -> Self {
        Self {
            alter_first_authored_transform: true,
            ..Self::none()
        }
    }

    const fn altered_spatial(fault: test_support::SpatialBuildFault) -> Self {
        Self {
            spatial: Some(fault),
            ..Self::none()
        }
    }

    const fn altered_deformation(fault: test_support::DeformationBuildFault) -> Self {
        Self {
            deformation: Some(fault),
            ..Self::none()
        }
    }

    const fn minimal_fallback() -> Self {
        Self {
            panic_central_validator: true,
            ..Self::none()
        }
    }
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum NodeSceneConstructionRejection<E = StoreRuntimeError>
where
    E: std::error::Error + Send + Sync + 'static,
{
    #[error("spatial authoring validation rejected the Scene batch")]
    SpatialAuthoring(#[source] SpatialAuthoringFailure<E>),
    #[error("node-domain authoring validation rejected the Scene batch")]
    NodeAuthoring(#[source] NodeAuthoringFailure<E>),
    #[error("appearance-domain authoring validation rejected the Scene batch")]
    AppearanceAuthoring(#[source] AppearanceAuthoringFailure<E>),
    #[error("geometry-domain authoring validation rejected the Scene batch")]
    GeometryAuthoring(#[source] GeometryAuthoringFailure<E>),
    #[error("deformation-domain authoring validation rejected the Scene batch")]
    DeformationAuthoring(#[source] DeformationAuthoringFailure<E>),
    #[error("animation-domain authoring validation rejected the Scene batch")]
    AnimationAuthoring(#[source] AnimationAuthoringFailure<E>),
    #[error("profile owner catalog construction rejected the Scene batch")]
    ProfileOwnerCatalog(#[source] ProfileOwnerCatalogError),
    #[error("profile authoring validation rejected the Scene batch")]
    ProfileAuthoring(#[source] ProfileAuthoringFailure<E>),
    #[error("aggregate authoring validation rejected the Scene batch")]
    Aggregate(#[source] SceneAuthoringAggregateError),
    #[error("canonical Scene physical planning rejected the validated batch")]
    Planning(#[source] StorePlanError),
    #[error("canonical Scene materialization rejected the sealed construction plan")]
    Materialization(#[source] E),
    #[error("Scene relation workspace exceeds the configured limit")]
    SceneRelations(#[source] SceneAuthoringAggregateError),
    #[error("geometry relations rejected the actual Scene tables")]
    GeometryRelations(#[source] super::super::production::GeometryAuthoringSemanticError),
    #[error("appearance relations rejected the actual Scene tables")]
    AppearanceRelations(#[source] super::super::production::AppearanceAuthoringSemanticError),
    #[error("animation relations rejected the actual Scene tables")]
    AnimationRelations(#[source] super::super::production::AnimationAuthoringSemanticError),
    #[error("profile relations rejected the actual Scene tables")]
    ProfileRelations(#[source] super::super::production::ProfileAuthoringSemanticError),
    #[error("central validation rejected the actual Scene tables")]
    CentralValidation,
    #[error("central validation of the materialized Scene was interrupted")]
    CentralValidationInterrupted(#[source] E),
}

impl<E> NodeSceneConstructionRejection<E>
where
    E: std::error::Error + Send + Sync + 'static,
{
    const fn stable_code(&self) -> u32 {
        match self {
            Self::SpatialAuthoring(_) => NODE_SCENE_SPATIAL_AUTHORING_REJECTION_CODE,
            Self::NodeAuthoring(_) => NODE_SCENE_NODE_AUTHORING_REJECTION_CODE,
            Self::AppearanceAuthoring(_) | Self::AppearanceRelations(_) => {
                NODE_SCENE_APPEARANCE_AUTHORING_REJECTION_CODE
            }
            Self::GeometryAuthoring(_) | Self::GeometryRelations(_) => {
                NODE_SCENE_GEOMETRY_AUTHORING_REJECTION_CODE
            }
            Self::DeformationAuthoring(_) => NODE_SCENE_DEFORMATION_AUTHORING_REJECTION_CODE,
            Self::AnimationAuthoring(_) | Self::AnimationRelations(_) => {
                NODE_SCENE_ANIMATION_AUTHORING_REJECTION_CODE
            }
            Self::ProfileOwnerCatalog(_) => NODE_SCENE_PROFILE_OWNER_CATALOG_REJECTION_CODE,
            Self::ProfileAuthoring(_) | Self::ProfileRelations(_) => {
                NODE_SCENE_PROFILE_AUTHORING_REJECTION_CODE
            }
            Self::Aggregate(_) | Self::SceneRelations(_) => {
                NODE_SCENE_AGGREGATE_AUTHORING_REJECTION_CODE
            }
            Self::Planning(_) => NODE_SCENE_PLANNING_REJECTION_CODE,
            Self::Materialization(_) => NODE_SCENE_STORAGE_REJECTION_CODE,
            Self::CentralValidation => NODE_SCENE_BUILD_INVARIANT_CODE,
            Self::CentralValidationInterrupted(_) => NODE_SCENE_BUILD_INVARIANT_CODE,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct SceneEvidenceCounts {
    pub(in crate::canonical_scene::store) node_count: u32,
    pub(in crate::canonical_scene::store) camera_count: u32,
    pub(in crate::canonical_scene::store) light_count: u32,
    pub(in crate::canonical_scene::store) image_count: u32,
    pub(in crate::canonical_scene::store) sampler_count: u32,
    pub(in crate::canonical_scene::store) texture_count: u32,
    pub(in crate::canonical_scene::store) material_count: u32,
    pub(in crate::canonical_scene::store) material_binding_count: u32,
    pub(in crate::canonical_scene::store) logical_mesh_count: u32,
    pub(in crate::canonical_scene::store) primitive_count: u32,
    pub(in crate::canonical_scene::store) attribute_count: u32,
    pub(in crate::canonical_scene::store) mesh_instance_count: u32,
    pub(in crate::canonical_scene::store) skin_count: u32,
    pub(in crate::canonical_scene::store) logical_morph_count: u32,
    pub(in crate::canonical_scene::store) morph_definition_count: u32,
    pub(in crate::canonical_scene::store) primitive_deformation_count: u32,
    pub(in crate::canonical_scene::store) morph_target_count: u32,
    pub(in crate::canonical_scene::store) morph_delta_count: u32,
    pub(in crate::canonical_scene::store) animation_clip_count: u32,
    pub(in crate::canonical_scene::store) animation_channel_count: u32,
}

impl SceneEvidenceCounts {
    pub(in crate::canonical_scene::store) fn from_tables(tables: &SceneTables) -> Option<Self> {
        let nodes = tables.nodes.as_ref();
        let spatial = tables.spatial.as_ref();
        let appearance = tables.appearance.rows.as_ref();
        let geometry = tables.geometry.as_ref();
        let deformation = tables.deformation.as_ref();
        let animation = tables.animation.as_ref();
        let count = |value: usize| u32::try_from(value).ok();
        Some(Self {
            node_count: count(nodes.nodes.len())?,
            camera_count: count(spatial.cameras.len())?,
            light_count: count(spatial.lights.len())?,
            image_count: count(appearance.images.len())?,
            sampler_count: count(appearance.samplers.len())?,
            texture_count: count(appearance.textures.len())?,
            material_count: count(appearance.materials.len())?,
            material_binding_count: count(appearance.bindings.len())?,
            logical_mesh_count: count(geometry.logical_meshes.len())?,
            primitive_count: count(geometry.primitives.len())?,
            attribute_count: count(geometry.attributes.len())?,
            mesh_instance_count: count(geometry.mesh_instances.len())?,
            skin_count: count(deformation.skins.len())?,
            logical_morph_count: count(deformation.logical_morphs.len())?,
            morph_definition_count: count(deformation.morph_definitions.len())?,
            primitive_deformation_count: count(deformation.primitives.len())?,
            morph_target_count: count(deformation.morph_targets.len())?,
            morph_delta_count: count(deformation.morph_deltas.len())?,
            animation_clip_count: count(animation.clips.len())?,
            animation_channel_count: count(animation.channels.len())?,
        })
    }

    pub(in crate::canonical_scene::store) fn profile_owner_layout(
        self,
    ) -> Option<crate::canonical_scene::store::production::ProfileOwnerLayout> {
        use crate::canonical_scene::store::production::{ProfileOwnerCounts, ProfileOwnerLayout};
        ProfileOwnerLayout::try_new(ProfileOwnerCounts {
            nodes: self.node_count.checked_sub(1)?,
            cameras: self.camera_count,
            lights: self.light_count,
            images: self.image_count,
            samplers: self.sampler_count,
            textures: self.texture_count,
            texture_bindings: self.material_binding_count,
            materials: self.material_count,
            logical_meshes: self.logical_mesh_count,
            primitives: self.primitive_count,
            attributes: self.attribute_count,
            mesh_instances: self.mesh_instance_count,
            skins: self.skin_count,
            morph_definitions: self.morph_definition_count,
            morph_deltas: self.morph_delta_count,
            animation_clips: self.animation_clip_count,
            animation_channels: self.animation_channel_count,
        })
        .ok()
    }
}
/// One closed set of actual owners and the proof minted for those same tables.
/// No externally supplied proof or retained-root pairing enters this owner.
pub(in crate::canonical_scene::store) struct NodeSceneCandidate {
    tables: SceneTables,
    proof: NodeSceneValidationProof,
}

impl NodeSceneCandidate {
    pub(in crate::canonical_scene::store) fn from_validated(
        tables: SceneTables,
        proof: NodeSceneValidationProof,
    ) -> Self {
        Self { tables, proof }
    }

    pub(in crate::canonical_scene::store) fn into_scene(
        self,
        generation: SceneGenerationId,
        lineage: StoreOutputLineage,
    ) -> SceneStorage {
        SceneStorage {
            generation,
            tables: self.tables,
            lineage,
            proof: self.proof.bind_generation(generation),
            #[cfg(test)]
            semantic_read_fault: None,
        }
    }
}

/// Private inspector over a centrally validated node-domain Scene.
pub(in crate::canonical_scene::store) struct SceneStorage {
    generation: SceneGenerationId,
    tables: super::super::typed_storage::SceneTables,
    lineage: StoreOutputLineage,
    proof: NodeSceneValidationProof,
    #[cfg(test)]
    semantic_read_fault: Option<semantic::NodeSceneSemanticReadFault>,
}

impl SceneStorage {
    pub(in crate::canonical_scene::store) fn lineage(&self) -> &StoreOutputLineage {
        &self.lineage
    }

    pub(in crate::canonical_scene::store) fn read_nodes(
        &self,
    ) -> &super::super::typed_storage::NodeStorage {
        self.tables.nodes.as_ref()
    }

    pub(in crate::canonical_scene::store) fn read_spatial(
        &self,
    ) -> &super::super::typed_storage::spatial::SpatialStorage {
        self.tables.spatial.as_ref()
    }

    pub(in crate::canonical_scene::store) fn read_geometry(
        &self,
    ) -> &super::super::typed_storage::GeometryStorage {
        self.tables.geometry.as_ref()
    }

    pub(in crate::canonical_scene::store) fn read_deformation(
        &self,
    ) -> &super::super::typed_storage::deformation::DeformationStorage {
        self.tables.deformation.as_ref()
    }

    pub(in crate::canonical_scene::store) fn read_animation(
        &self,
    ) -> &super::super::typed_storage::animation::AnimationStorage {
        self.tables.animation.as_ref()
    }

    pub(in crate::canonical_scene::store) fn read_appearance(
        &self,
    ) -> &super::super::typed_storage::appearance::AppearanceStorage {
        &self.tables.appearance
    }

    pub(in crate::canonical_scene::store) fn read_profile(
        &self,
    ) -> &super::super::typed_storage::profile::ProfileStorage {
        &self.tables.profile
    }
    pub(in crate::canonical_scene::store) const fn read_proof(&self) -> &NodeSceneValidationProof {
        &self.proof
    }
}
