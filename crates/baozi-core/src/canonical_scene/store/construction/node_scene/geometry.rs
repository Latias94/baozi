//! Admission adapters for the actual private node/geometry table owners.

#[cfg(test)]
use super::NodeSceneBuildFaults;
use crate::canonical_scene::store::production::{PreparedGeometryBatch, ValidatedNodeBatch};
use crate::canonical_scene::store::typed_storage::build::{
    GeometryStorageBuildError, GeometryStoragePlan, NodeStoragePlan, NonFiniteGeometryValue,
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::{GeometryStorage, NodeStorage};
use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage as RetainedStorage, StoreOutputExecution, StoreOutputStorageBuildControl,
    StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

impl<O, PP, U> TypedStorageBuildControl for StoreOutputStorageBuildControl<'_, '_, O, PP, U>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    type Error = StoreRuntimeError;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        StoreOutputStorageBuildControl::run_unit(self, action).map_err(StoreRuntimeError::from)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        StoreOutputStorageBuildControl::run_string_unit(self, action)
            .map_err(StoreRuntimeError::from)
    }
}

pub(super) fn retain_nodes<O, PP, U, R>(
    execution: &mut StoreOutputExecution<'_, O, PP, U>,
    plan: NodeStoragePlan,
    batch: &ValidatedNodeBatch<'_, R>,
    #[cfg(test)] faults: &mut NodeSceneBuildFaults,
) -> Result<RetainedStorage<NodeStorage>, StoreRuntimeError>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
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

pub(super) fn retain_geometry<O, PP, U, R, NR>(
    execution: &mut StoreOutputExecution<'_, O, PP, U>,
    plan: GeometryStoragePlan,
    batch: &PreparedGeometryBatch<'_, R>,
    nodes: &ValidatedNodeBatch<'_, NR>,
) -> Result<RetainedStorage<GeometryStorage>, StoreOutputStorageBuildError<NonFiniteGeometryValue>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    execution.try_retain_storage(
        plan.capacities(),
        plan.work().map_err(StoreRuntimeError::Plan)?,
        plan.name_bytes() as u64,
        |control| {
            plan.build(batch, nodes, control)
                .map_err(|error| match error {
                    GeometryStorageBuildError::Storage(error) => {
                        StoreOutputStorageBuildError::Runtime(map_build(error))
                    }
                    GeometryStorageBuildError::NonFinite(value) => {
                        StoreOutputStorageBuildError::Rejected(value)
                    }
                })
        },
    )
}

pub(super) fn map_build(error: TypedStorageBuildError<StoreRuntimeError>) -> StoreRuntimeError {
    match error {
        TypedStorageBuildError::AllocationFailed => StoreRuntimeError::BatchAllocationFailed,
        TypedStorageBuildError::Capacity(cause) => StoreRuntimeError::Plan(cause.into()),
        TypedStorageBuildError::Invariant => StoreRuntimeError::ConstructionInvariantUnverified,
        TypedStorageBuildError::Control(cause) => cause,
    }
}

pub(super) fn map_storage_build(
    error: TypedStorageBuildError<StoreRuntimeError>,
) -> StoreOutputStorageBuildError<std::convert::Infallible> {
    StoreOutputStorageBuildError::Runtime(map_build(error))
}
