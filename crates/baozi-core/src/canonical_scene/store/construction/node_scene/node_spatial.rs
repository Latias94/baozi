//! Pending output admission for spatial data followed by its node placements.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::input::NodeAuthoringBatch;
use crate::canonical_scene::store::production::{
    NodeAuthoringFailure, SceneDomainMetrics, ScopedAuthoringControl, SpatialAuthoringFailure,
    node_metrics,
};
use crate::canonical_scene::store::typed_storage::NodeStorage;
use crate::canonical_scene::store::typed_storage::node::NodeAuthoringSemanticError;
use crate::canonical_scene::store::typed_storage::node::build::{
    NodeStorageBuildError, measure_nodes,
};
use crate::canonical_scene::store::typed_storage::spatial::build::SpatialStorageBuildError;
use crate::canonical_scene::store::typed_storage::spatial::construction::SpatialConstruction;
use crate::canonical_scene::store::typed_storage::spatial::{
    SpatialAuthoringSemanticError, SpatialStorage,
};

use super::NodeSceneConstructionRejection;
use super::geometry::map_build;

/// Only producer semantic detail crosses this adapter; runtime failures retain their cause.
#[derive(Debug, thiserror::Error, Clone, Copy)]
pub(in crate::canonical_scene::store) enum NodeSpatialSemanticError {
    #[error(transparent)]
    Node(#[from] NodeAuthoringSemanticError),
    #[error(transparent)]
    Spatial(#[from] SpatialAuthoringSemanticError),
}

pub(in crate::canonical_scene::store) fn retain_spatial<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    construction: SpatialConstruction<'_>,
) -> Result<SpatialStorage, StoreOutputStorageBuildError<SpatialAuthoringSemanticError, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let shape = construction.storage_shape();
    storage.build_inline(shape.capacities(), 0, |storage| {
        construction
            .build(storage.execution())
            .map_err(|error| match error {
                SpatialStorageBuildError::Semantic(error) => {
                    StoreOutputStorageBuildError::Rejected(error)
                }
                SpatialStorageBuildError::Storage(error) => {
                    StoreOutputStorageBuildError::Runtime(map_build(error))
                }
            })
    })
}

pub(in crate::canonical_scene::store) fn retain_nodes<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    input: NodeAuthoringBatch<'_>,
    spatial: &SpatialStorage,
    limits: SceneValidationLimits,
) -> Result<(NodeStorage, SceneDomainMetrics), NodeSceneConstructionRejection<StoreRuntimeError<D>>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let construction = measure_nodes(
        input,
        limits,
        &mut ScopedAuthoringControl::new(storage.execution()),
    )
    .map_err(NodeSceneConstructionRejection::NodeAuthoring)?;
    // Measurement has released graph scratch before the final factory borrows output storage.
    let shape = construction.storage_shape();
    let nodes = storage
        .build_inline(
            shape.capacities(),
            u64::try_from(shape.name_bytes()).map_err(|_| {
                NodeSceneConstructionRejection::Materialization(
                    StoreRuntimeError::AccountingOverflow,
                )
            })?,
            |storage| {
                construction
                    .build(spatial, storage.execution())
                    .map_err(|error| match error {
                        NodeStorageBuildError::Node(error) => {
                            StoreOutputStorageBuildError::Rejected(NodeSpatialSemanticError::Node(
                                error,
                            ))
                        }
                        NodeStorageBuildError::Spatial(error) => {
                            StoreOutputStorageBuildError::Rejected(
                                NodeSpatialSemanticError::Spatial(error),
                            )
                        }
                        NodeStorageBuildError::Storage(error) => {
                            StoreOutputStorageBuildError::Runtime(map_build(error))
                        }
                    })
            },
        )
        .map_err(|cause| match cause {
            StoreOutputStorageBuildError::Runtime(cause) => {
                NodeSceneConstructionRejection::Materialization(cause)
            }
            StoreOutputStorageBuildError::Rejected(NodeSpatialSemanticError::Node(cause)) => {
                NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Semantic(cause))
            }
            StoreOutputStorageBuildError::Rejected(NodeSpatialSemanticError::Spatial(cause)) => {
                NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Semantic(
                    cause,
                ))
            }
        })?;
    Ok((nodes, node_metrics(&construction)))
}
