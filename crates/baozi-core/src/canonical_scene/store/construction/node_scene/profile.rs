//! Retain the source closure and metadata inside the pending output.

use std::fmt::Debug;

use crate::canonical_scene::store::typed_storage::profile::build::ProfileStorageBuildError;
use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
use crate::canonical_scene::store::typed_storage::profile::{
    MetadataPayloads, ProfileAuthoringFailure, ProfileAuthoringSemanticError, ProfileState,
    ProfileStorage,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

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
    let (sources, source_origins) = storage
        .build_inline(
            source_plan.capacities(),
            source_plan.text_bytes() as u64,
            |storage| {
                construction
                    .build_sources(storage.execution())
                    .map_err(map_profile_build)
            },
        )
        .map_err(map_rejection)?;
    let (metadata, metadata_entries) = if let Some(plan) = construction.metadata_plan() {
        storage
            .build_inline(plan.capacities(), plan.text_bytes() as u64, |storage| {
                construction
                    .build_metadata(&sources.sources, storage.execution())
                    .map_err(map_profile_build)
            })
            .map_err(map_rejection)?
    } else {
        (MetadataPayloads::empty(), Vec::new())
    };
    Ok(ProfileStorage {
        sources,
        state: ProfileState {
            source_origins,
            metadata_entries,
        },
        metadata,
    })
}

fn map_profile_build<D>(
    error: ProfileStorageBuildError<StoreRuntimeError<D>>,
) -> StoreOutputStorageBuildError<ProfileAuthoringSemanticError, D> {
    match error {
        ProfileStorageBuildError::Storage(error) => StoreOutputStorageBuildError::from(error),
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
