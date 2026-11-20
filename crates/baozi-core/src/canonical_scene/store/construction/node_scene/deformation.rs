//! Builds deformation inside the consumed source-bound pending output.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError, UniqueOutputStorage,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::canonical_scene::store::typed_storage::deformation::DeformationStorage;
use crate::canonical_scene::store::typed_storage::deformation::construction::DeformationConstruction;
use crate::canonical_scene::store::typed_storage::deformation::error::{
    DeformationAuthoringFailure, DeformationAuthoringSemanticError, DeformationStorageBuildError,
};

use super::geometry::map_build;
use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn retain_deformation<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    construction: DeformationConstruction<'_, '_>,
) -> Result<UniqueOutputStorage<DeformationStorage>, SceneConstructionRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    storage
        .build_unique(
            construction.capacities().map_err(StoreRuntimeError::Plan)?,
            construction.name_bytes() as u64,
            |storage| {
                construction
                    .build(storage.execution())
                    .map_err(map_deformation_build)
            },
        )
        .map_err(map_rejection)
}

fn map_deformation_build<D>(
    error: DeformationStorageBuildError<StoreRuntimeError<D>>,
) -> StoreOutputStorageBuildError<DeformationAuthoringSemanticError, D> {
    match error {
        DeformationStorageBuildError::Storage(error) => {
            StoreOutputStorageBuildError::Runtime(map_build(error))
        }
        DeformationStorageBuildError::Semantic(error) => {
            StoreOutputStorageBuildError::Rejected(error)
        }
    }
}

fn map_rejection<D>(
    error: StoreOutputStorageBuildError<DeformationAuthoringSemanticError, D>,
) -> SceneConstructionRejection<D>
where
    D: Copy + Debug + Send + Sync + 'static,
{
    match error {
        StoreOutputStorageBuildError::Runtime(error) => {
            NodeSceneConstructionRejection::Materialization(error)
        }
        StoreOutputStorageBuildError::Rejected(error) => {
            NodeSceneConstructionRejection::DeformationAuthoring(
                DeformationAuthoringFailure::Semantic(error),
            )
        }
    }
    .into()
}
