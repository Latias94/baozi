use super::super::production::{
    AnimationAuthoringFailure, AppearanceAuthoringFailure, DeformationAuthoringFailure,
    GeometryAuthoringFailure, NodeAuthoringFailure, ProfileAuthoringFailure,
    ProfileOwnerCatalogError, SceneAuthoringAggregateError, SpatialAuthoringFailure,
};
use super::super::typed_storage::SceneTables;
use crate::identity::SceneGenerationId;
use thiserror::Error;

pub(in crate::canonical_scene::store) mod appearance;
pub(in crate::canonical_scene::store) mod deformation;
pub(crate) mod edit;
mod geometry;
mod materialization;
pub(in crate::canonical_scene::store) mod node_spatial;
pub(in crate::canonical_scene::store) use materialization::NodeSceneConstruction;
pub use materialization::{
    SceneCommonFunctions, SceneCommonInput, SceneConstructionRejection, SceneGeometryOutput,
    SceneHead, SceneHeadFunction, SceneTailFunction, finish_scene_tail,
};
mod profile;
mod publication;
pub use publication::{SceneCandidate, SceneDirectCompletion};
pub(in crate::canonical_scene::store) mod scratch;
pub(in crate::canonical_scene::store) mod semantic;
pub(in crate::canonical_scene::store) mod snapshot;
#[cfg(test)]
mod test_support;
#[cfg(test)]
pub(in crate::canonical_scene::store) use test_support::{
    NodeSceneConstructionTerminal, NodeSceneDraftBuild, NodeSceneSuccessParts,
    NodeSceneTestTransaction, PendingNodeSceneDraft,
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

#[cfg(test)]
#[derive(Clone, Copy)]
struct NodeSceneBuildFaults {
    panic_relations: bool,
}

#[cfg(test)]
impl NodeSceneBuildFaults {
    const fn none() -> Self {
        Self {
            panic_relations: false,
        }
    }
    const fn panicking_relations() -> Self {
        Self {
            panic_relations: true,
        }
    }
}

#[derive(Debug, Error)]
pub(in crate::canonical_scene::store) enum NodeSceneConstructionRejection<E>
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
    #[error("deformation relations rejected the actual Scene tables")]
    DeformationRelations(#[source] super::super::production::DeformationAuthoringSemanticError),
    #[error("spatial placements rejected the actual Scene tables")]
    SpatialRelations(#[source] super::super::production::SpatialAuthoringSemanticError),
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
            Self::SpatialAuthoring(_) | Self::SpatialRelations(_) => {
                NODE_SCENE_SPATIAL_AUTHORING_REJECTION_CODE
            }
            Self::NodeAuthoring(_) => NODE_SCENE_NODE_AUTHORING_REJECTION_CODE,
            Self::AppearanceAuthoring(_) | Self::AppearanceRelations(_) => {
                NODE_SCENE_APPEARANCE_AUTHORING_REJECTION_CODE
            }
            Self::GeometryAuthoring(_) | Self::GeometryRelations(_) => {
                NODE_SCENE_GEOMETRY_AUTHORING_REJECTION_CODE
            }
            Self::DeformationAuthoring(_) | Self::DeformationRelations(_) => {
                NODE_SCENE_DEFORMATION_AUTHORING_REJECTION_CODE
            }
            Self::AnimationAuthoring(_) | Self::AnimationRelations(_) => {
                NODE_SCENE_ANIMATION_AUTHORING_REJECTION_CODE
            }
            Self::ProfileOwnerCatalog(_) => NODE_SCENE_PROFILE_OWNER_CATALOG_REJECTION_CODE,
            Self::ProfileAuthoring(_) => NODE_SCENE_PROFILE_AUTHORING_REJECTION_CODE,
            Self::Aggregate(_) | Self::SceneRelations(_) => {
                NODE_SCENE_AGGREGATE_AUTHORING_REJECTION_CODE
            }
            Self::Materialization(_) => NODE_SCENE_STORAGE_REJECTION_CODE,
            Self::CentralValidation => NODE_SCENE_BUILD_INVARIANT_CODE,
            Self::CentralValidationInterrupted(_) => NODE_SCENE_BUILD_INVARIANT_CODE,
        }
    }
}

/// Actual owners accepted together by the Scene relation closure.
pub struct SceneBuiltTables {
    tables: SceneTables,
}

impl SceneBuiltTables {
    pub(in crate::canonical_scene::store) fn from_tables(tables: SceneTables) -> Self {
        Self { tables }
    }

    pub(in crate::canonical_scene::store) fn into_scene(
        self,
        generation: SceneGenerationId,
    ) -> SceneStorage {
        SceneStorage {
            generation,
            tables: self.tables,
            #[cfg(test)]
            semantic_read_fault: None,
        }
    }
}

/// Private inspector over a centrally validated node-domain Scene.
pub(in crate::canonical_scene::store) struct SceneStorage {
    generation: SceneGenerationId,
    tables: super::super::typed_storage::SceneTables,
    #[cfg(test)]
    semantic_read_fault: Option<semantic::NodeSceneSemanticReadFault>,
}

impl SceneStorage {
    pub(in crate::canonical_scene::store) fn read_nodes(
        &self,
    ) -> &super::super::typed_storage::NodeStorage {
        &self.tables.nodes
    }

    pub(in crate::canonical_scene::store) fn read_spatial(
        &self,
    ) -> &super::super::typed_storage::spatial::SpatialStorage {
        &self.tables.spatial
    }

    pub(in crate::canonical_scene::store) fn read_geometry(
        &self,
    ) -> &super::super::typed_storage::GeometryStorage {
        &self.tables.geometry
    }

    pub(in crate::canonical_scene::store) fn read_deformation(
        &self,
    ) -> &super::super::typed_storage::deformation::DeformationStorage {
        &self.tables.deformation
    }

    pub(in crate::canonical_scene::store) fn read_animation(
        &self,
    ) -> &super::super::typed_storage::animation::AnimationStorage {
        &self.tables.animation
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
}
