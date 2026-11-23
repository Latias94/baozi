#![allow(
    clippy::result_large_err,
    reason = "operation failures retain bounded store evidence inline without a failure-path allocation"
)]

use std::error::Error;
use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::StoreOutputExecution;
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

/// Core-owned control surface for one canonical authoring preflight.
///
/// Each work unit wraps the semantic action it accounts for. The scoped implementation
/// therefore admits attempted work immediately before that action and advances consumed work only
/// after it returns normally. The trait remains private to canonical Scene construction and
/// intentionally exposes no raw ledger key, progress channel, or terminal owner.
/// The operation owns the shared weighted cancellation cadence. Callers retain explicit
/// entry and completion checkpoints. A completed semantic error precedes a later checkpoint,
/// while an already observed runtime failure still prevents the action from returning a value.
pub(in crate::canonical_scene::store) trait CanonicalAuthoringControl {
    type Error: Error + Send + Sync + 'static;

    fn poll(&mut self) -> Result<(), Self::Error>;

    fn run_unit<R>(&mut self, action: impl FnMut() -> R) -> Result<R, Self::Error>;

    fn run_copy_unit<R: Copy>(&mut self, action: impl Fn() -> R + Copy) -> Result<R, Self::Error> {
        self.run_unit(action)
    }
}

// Authoring checks share the original output execution's admission and control debt.
impl<O, PP, U, D> CanonicalAuthoringControl for StoreOutputExecution<'_, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    type Error = StoreRuntimeError<D>;

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.checkpoint().map_err(StoreRuntimeError::from)
    }

    fn run_unit<R>(&mut self, action: impl FnMut() -> R) -> Result<R, Self::Error> {
        StoreOutputExecution::run_unit(self, action).map_err(StoreRuntimeError::from)
    }

    fn run_copy_unit<R: Copy>(&mut self, action: impl Fn() -> R + Copy) -> Result<R, Self::Error> {
        self.run_copy(1, action).map_err(StoreRuntimeError::from)
    }
}
