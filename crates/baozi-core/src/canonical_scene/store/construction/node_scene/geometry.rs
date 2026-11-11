//! Admission adapters for the actual private node/geometry table owners.

use std::fmt::Debug;

#[cfg(test)]
use super::NodeSceneBuildFaults;
use crate::canonical_scene::store::production::{
    GeometryAuthoringSemanticError, ValidatedNodeBatch,
};
use crate::canonical_scene::store::typed_storage::build::{
    NodeStoragePlan, TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::geometry::build::{
    GeometryConstruction, GeometryStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::{GeometryStorage, NodeStorage};
use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage as RetainedStorage, StoreOutputExecution, StoreOutputStorageBuildControl,
    StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

impl<O, PP, U, P, D> TypedStorageBuildControl
    for StoreOutputStorageBuildControl<'_, '_, O, PP, U, P, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    type Error = StoreRuntimeError<P, D>;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        StoreOutputStorageBuildControl::run_unit(self, action).map_err(StoreRuntimeError::from)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        StoreOutputStorageBuildControl::run_string_unit(self, action)
            .map_err(StoreRuntimeError::from)
    }

    fn run_bounded_unit<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        StoreOutputStorageBuildControl::run_bounded(self, max_cost, action)
            .map_err(StoreRuntimeError::from)
    }
}

pub(super) fn retain_nodes<O, PP, U, R, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    plan: NodeStoragePlan,
    batch: &ValidatedNodeBatch<'_, R>,
    #[cfg(test)] faults: &mut NodeSceneBuildFaults,
) -> Result<RetainedStorage<NodeStorage>, StoreRuntimeError<P, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    execution
        .try_retain_storage(
            plan.capacities(),
            plan.work().map_err(StoreRuntimeError::Plan)?,
            plan.name_bytes() as u64,
            |control| {
                #[allow(unused_mut)]
                let (mut storage, backing_bytes, backing_allocations) =
                    plan.build(batch, control).map_err(map_build)?;
                #[cfg(test)]
                if faults.alter_first_authored_transform
                    && let Some(node) = storage.nodes.get_mut(1)
                {
                    match &mut node.transform {
                        crate::canonical_scene::store::typed_storage::StoredTransform::Matrix(
                            matrix,
                        ) => matrix.cols[0][0] = f32::NAN,
                        crate::canonical_scene::store::typed_storage::StoredTransform::Trs {
                            translation,
                            ..
                        } => translation.x = f32::NAN,
                        _ => {}
                    }
                    faults.alter_first_authored_transform = false;
                }
                #[cfg(test)]
                if let Some(fault) = faults.spatial {
                    fault.corrupt_nodes(&mut storage);
                }
                Ok((storage, backing_bytes, backing_allocations))
            },
        )
        .map_err(StoreOutputStorageBuildError::into_runtime)
}

pub(super) fn retain_geometry<O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    construction: GeometryConstruction<'_>,
    canonical_index_by_local: &[u32],
) -> Result<
    RetainedStorage<GeometryStorage>,
    StoreOutputStorageBuildError<GeometryAuthoringSemanticError, P, D>,
>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    execution.try_retain_storage(
        construction.capacities().map_err(StoreRuntimeError::Plan)?,
        construction.work().map_err(StoreRuntimeError::Plan)?,
        construction.name_bytes() as u64,
        |control| {
            construction
                .build(canonical_index_by_local, control)
                .map_err(|error| match error {
                    GeometryStorageBuildError::Storage(error) => {
                        StoreOutputStorageBuildError::Runtime(map_build(error))
                    }
                    GeometryStorageBuildError::Semantic(value) => {
                        StoreOutputStorageBuildError::Rejected(value)
                    }
                })
        },
    )
}

pub(super) fn map_build<P, D>(
    error: TypedStorageBuildError<StoreRuntimeError<P, D>>,
) -> StoreRuntimeError<P, D> {
    match error {
        TypedStorageBuildError::AllocationFailed => StoreRuntimeError::BatchAllocationFailed,
        TypedStorageBuildError::Capacity(cause) => StoreRuntimeError::Plan(cause.into()),
        TypedStorageBuildError::Invariant => StoreRuntimeError::ConstructionInvariantUnverified,
        TypedStorageBuildError::Control(cause) => cause,
    }
}

pub(super) fn map_storage_build<P, D>(
    error: TypedStorageBuildError<StoreRuntimeError<P, D>>,
) -> StoreOutputStorageBuildError<std::convert::Infallible, P, D> {
    StoreOutputStorageBuildError::Runtime(map_build(error))
}
