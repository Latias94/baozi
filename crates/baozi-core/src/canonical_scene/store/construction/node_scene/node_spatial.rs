//! Retained admission for the actual spatial owner followed by its node placements.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage as RetainedStorage, StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::canonical_scene::store::typed_storage::NodeStorage;
use crate::canonical_scene::store::typed_storage::node::NodeAuthoringSemanticError;
use crate::canonical_scene::store::typed_storage::node::build::NodeStorageBuildError;
use crate::canonical_scene::store::typed_storage::node::construction::NodeConstruction;
use crate::canonical_scene::store::typed_storage::spatial::build::SpatialStorageBuildError;
use crate::canonical_scene::store::typed_storage::spatial::construction::SpatialConstruction;
use crate::canonical_scene::store::typed_storage::spatial::{
    SpatialAuthoringSemanticError, SpatialStorage,
};

use super::geometry::map_build;

/// Only producer semantic detail crosses this adapter; runtime failures retain their cause.
#[derive(Debug, thiserror::Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum NodeSpatialSemanticError {
    #[error(transparent)]
    Node(#[from] NodeAuthoringSemanticError),
    #[error(transparent)]
    Spatial(#[from] SpatialAuthoringSemanticError),
}

pub(in crate::canonical_scene::store) fn retain_spatial<O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    construction: SpatialConstruction<'_>,
) -> Result<
    RetainedStorage<SpatialStorage>,
    StoreOutputStorageBuildError<SpatialAuthoringSemanticError, P, D>,
>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    let shape = construction.storage_shape();
    execution.try_retain_storage(
        shape.capacities(),
        shape.work().map_err(StoreRuntimeError::Plan)?,
        0,
        |control| {
            construction.build(control).map_err(|error| match error {
                SpatialStorageBuildError::Semantic(error) => {
                    StoreOutputStorageBuildError::Rejected(error)
                }
                SpatialStorageBuildError::Storage(error) => {
                    StoreOutputStorageBuildError::Runtime(map_build(error))
                }
            })
        },
    )
}

pub(in crate::canonical_scene::store) fn retain_nodes<O, PP, U, R, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    construction: &NodeConstruction<'_, R>,
    spatial: &SpatialStorage,
) -> Result<
    RetainedStorage<NodeStorage>,
    StoreOutputStorageBuildError<NodeSpatialSemanticError, P, D>,
>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    let shape = construction.storage_shape();
    execution.try_retain_storage(
        shape.capacities(),
        shape.work().map_err(StoreRuntimeError::Plan)?,
        u64::try_from(shape.name_bytes()).map_err(|_| StoreRuntimeError::AccountingOverflow)?,
        |control| {
            construction
                .build(spatial, control)
                .map_err(|error| match error {
                    NodeStorageBuildError::Node(error) => StoreOutputStorageBuildError::Rejected(
                        NodeSpatialSemanticError::Node(error),
                    ),
                    NodeStorageBuildError::Spatial(error) => {
                        StoreOutputStorageBuildError::Rejected(NodeSpatialSemanticError::Spatial(
                            error,
                        ))
                    }
                    NodeStorageBuildError::Storage(error) => {
                        StoreOutputStorageBuildError::Runtime(map_build(error))
                    }
                })
        },
    )
}
