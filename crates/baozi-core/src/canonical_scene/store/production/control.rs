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

/// Action-scoped adapter over the operation's numeric output execution.
///
/// Actions and explicit checkpoints use the operation's same weighted debt. No per-domain work
/// counter schedules another cadence. The execution borrow stays inside the authoring callback.
pub(in crate::canonical_scene::store) struct ScopedAuthoringControl<'borrow, 'op, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    execution: &'borrow mut StoreOutputExecution<'op, O, PP, U, D>,
}

impl<'borrow, 'op, O, PP, U, D> ScopedAuthoringControl<'borrow, 'op, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    pub(in crate::canonical_scene::store) const fn new(
        execution: &'borrow mut StoreOutputExecution<'op, O, PP, U, D>,
    ) -> Self {
        Self { execution }
    }
}

impl<O, PP, U, D> CanonicalAuthoringControl for ScopedAuthoringControl<'_, '_, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    type Error = StoreRuntimeError<D>;

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.execution.checkpoint().map_err(StoreRuntimeError::from)
    }

    fn run_unit<R>(&mut self, action: impl FnMut() -> R) -> Result<R, Self::Error> {
        self.execution
            .run_unit(action)
            .map_err(StoreRuntimeError::from)
    }

    fn run_copy_unit<R: Copy>(&mut self, action: impl Fn() -> R + Copy) -> Result<R, Self::Error> {
        self.execution
            .run_copy(1, action)
            .map_err(StoreRuntimeError::from)
    }
}
