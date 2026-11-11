//! Action control borrowed by the actual destination-relation algorithms.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::StoreOutputExecution;
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreWorkError};

pub(in crate::canonical_scene::store) trait TypedStorageValidationControl {
    type Error;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error>;
}

impl<O, PP, U, P, D> TypedStorageValidationControl for StoreOutputExecution<'_, O, PP, U, P, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    type Error = StoreWorkError<P, D>;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        StoreOutputExecution::run_unit(self, action).map(Some)
    }
}
