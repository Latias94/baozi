//! Retains one actual deformation owner from the consumed source-bound construction.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage, StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::canonical_scene::store::typed_storage::deformation::DeformationStorage;
use crate::canonical_scene::store::typed_storage::deformation::construction::DeformationConstruction;
use crate::canonical_scene::store::typed_storage::deformation::error::{
    DeformationAuthoringFailure, DeformationAuthoringSemanticError, DeformationStorageBuildError,
};

use super::geometry::map_build;
use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn retain_deformation<O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    construction: DeformationConstruction<'_, '_>,
) -> Result<SharedRetainedStorage<DeformationStorage>, SceneConstructionRejection<P, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    execution
        .try_retain_storage(
            construction.capacities().map_err(StoreRuntimeError::Plan)?,
            construction.work().map_err(StoreRuntimeError::Plan)?,
            construction.name_bytes() as u64,
            |control| construction.build(control).map_err(map_deformation_build),
        )
        .map_err(map_rejection)
}

fn map_deformation_build<P, D>(
    error: DeformationStorageBuildError<StoreRuntimeError<P, D>>,
) -> StoreOutputStorageBuildError<DeformationAuthoringSemanticError, P, D> {
    match error {
        DeformationStorageBuildError::Storage(error) => {
            StoreOutputStorageBuildError::Runtime(map_build(error))
        }
        DeformationStorageBuildError::Semantic(error) => {
            StoreOutputStorageBuildError::Rejected(error)
        }
    }
}

fn map_rejection<P, D>(
    error: StoreOutputStorageBuildError<DeformationAuthoringSemanticError, P, D>,
) -> SceneConstructionRejection<P, D>
where
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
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
