//! Runtime error adapters for checked storage writes.

use baozi_operation::__retained_store_integration::authority::StoreOutputStorageBuildError;
use baozi_operation::StoreRuntimeError;

use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildError;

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
