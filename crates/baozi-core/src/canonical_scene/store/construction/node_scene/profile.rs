//! Build source payloads and sparse descriptors inside the pending output.

use std::fmt::Debug;

use crate::canonical_scene::store::typed_storage::profile::build::ProfileStorageBuildError;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileAuthoringFailure, ProfileAuthoringSemanticError, ProfileStorage,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use super::geometry::map_build;
use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn retain_profile<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    construction: ProfileConstruction<'_, '_>,
) -> Result<ProfileStorage, SceneConstructionRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let source_plan = construction.source_plan();
    let metadata_plan = construction.metadata_plan();
    let state_plan = construction.state_plan();
    let plan_error = StoreRuntimeError::<D>::Plan;
    let sources = storage
        .build_inline(
            source_plan.capacities(),
            source_plan.work().map_err(plan_error)?,
            source_plan.text_bytes() as u64,
            |control| {
                source_plan
                    .build(&construction, control)
                    .map_err(map_profile_build)
            },
        )
        .map_err(map_rejection)?;
    let metadata = storage
        .build_inline(
            metadata_plan.capacities(),
            metadata_plan.work().map_err(plan_error)?,
            metadata_plan.text_bytes() as u64,
            |control| {
                metadata_plan
                    .build(&construction, control)
                    .map_err(map_profile_build)
            },
        )
        .map_err(map_rejection)?;
    let state = storage
        .build_inline_prepared(
            state_plan.capacities(),
            0,
            0,
            |storage| Ok(state_plan.build_fresh(&construction, &metadata, storage.execution())),
            |prepared, _control| prepared.map_err(map_profile_build),
        )
        .map_err(map_rejection)?;
    Ok(ProfileStorage {
        sources,
        state,
        metadata,
    })
}

fn map_profile_build<D>(
    error: ProfileStorageBuildError<StoreRuntimeError<D>>,
) -> StoreOutputStorageBuildError<ProfileAuthoringSemanticError, D> {
    match error {
        ProfileStorageBuildError::Storage(error) => {
            StoreOutputStorageBuildError::Runtime(map_build(error))
        }
        ProfileStorageBuildError::Semantic(error) => StoreOutputStorageBuildError::Rejected(error),
    }
}

fn map_rejection<D>(
    error: StoreOutputStorageBuildError<ProfileAuthoringSemanticError, D>,
) -> NodeSceneConstructionRejection<StoreRuntimeError<D>>
where
    D: Copy + Debug + Send + Sync + 'static,
{
    match error {
        StoreOutputStorageBuildError::Runtime(error) => {
            NodeSceneConstructionRejection::Materialization(error)
        }
        StoreOutputStorageBuildError::Rejected(error) => {
            NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(
                error,
            ))
        }
    }
}
