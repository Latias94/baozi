//! Admission adapters for the actual private node/geometry table owners.

use std::fmt::Debug;

use crate::canonical_scene::store::typed_storage::GeometryStorage;
use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildError;
use crate::canonical_scene::store::typed_storage::geometry::build::{
    GeometryConstruction, GeometryConstructionRejection,
};
use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

pub(super) fn retain_geometry<O, PP, U, D, E: Copy>(
    execution: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    construction: GeometryConstruction<'_, '_, E>,
    authored_node_count: usize,
) -> Result<GeometryStorage, StoreOutputStorageBuildError<GeometryConstructionRejection<E>, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    construction.retain(execution, authored_node_count)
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
