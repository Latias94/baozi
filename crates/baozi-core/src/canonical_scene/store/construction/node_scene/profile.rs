//! Retain real source payloads and sparse descriptors through the owning operation.

use std::fmt::Debug;

use crate::canonical_scene::store::typed_storage::profile::build::ProfileStorageBuildError;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileAuthoringFailure, ProfileAuthoringSemanticError, ProfileStorage,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use super::geometry::map_build;
use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn retain_profile<O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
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
    let sources = execution
        .try_retain_inline_storage(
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
    let metadata = execution
        .try_retain_inline_storage(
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
    let state = execution
        .try_retain_inline_storage_prepared(
            state_plan.capacities(),
            0,
            0,
            |execution| Ok(state_plan.build_fresh(&construction, metadata.as_ref(), execution)),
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
