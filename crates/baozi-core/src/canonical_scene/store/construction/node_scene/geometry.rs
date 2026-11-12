//! Admission adapters for the actual private node/geometry table owners.

use std::fmt::Debug;

use crate::canonical_scene::store::production::GeometryAuthoringSemanticError;
use crate::canonical_scene::store::typed_storage::GeometryStorage;
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage as RetainedStorage, StoreOutputExecution, StoreOutputStorageBuildControl,
    StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

impl<O, PP, U, D> TypedStorageBuildControl for StoreOutputStorageBuildControl<'_, '_, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    type Error = StoreRuntimeError<D>;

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

pub(super) fn retain_geometry<O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    construction: GeometryConstruction<'_>,
    canonical_index_by_local: &[u32],
) -> Result<
    RetainedStorage<GeometryStorage>,
    StoreOutputStorageBuildError<GeometryAuthoringSemanticError, D>,
>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    construction.retain(execution, canonical_index_by_local)
}

pub(super) fn map_build<D>(
    error: TypedStorageBuildError<StoreRuntimeError<D>>,
) -> StoreRuntimeError<D> {
    match error {
        TypedStorageBuildError::AllocationFailed => StoreRuntimeError::BatchAllocationFailed,
        TypedStorageBuildError::Capacity(cause) => StoreRuntimeError::Plan(cause.into()),
        TypedStorageBuildError::Invariant => StoreRuntimeError::ConstructionInvariantUnverified,
        TypedStorageBuildError::Control(cause) => cause,
    }
}

pub(super) fn map_storage_build<D>(
    error: TypedStorageBuildError<StoreRuntimeError<D>>,
) -> StoreOutputStorageBuildError<std::convert::Infallible, D> {
    StoreOutputStorageBuildError::Runtime(map_build(error))
}
