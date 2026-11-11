#![allow(
    clippy::result_large_err,
    reason = "operation failures retain bounded store evidence inline without a failure-path allocation"
)]

use std::error::Error;
use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, StoreOutputExecution,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey, StorePhaseKey,
    StoreRuntimeError,
};

use crate::SceneValidationWork;

/// Core-owned control surface for one canonical authoring preflight.
///
/// Each work unit wraps the semantic action it accounts for. The scoped implementation
/// therefore admits attempted work immediately before that action and advances consumed work only
/// after it returns normally. The trait remains private to canonical Scene construction and
/// intentionally exposes no raw ledger key, progress channel, or terminal owner.
pub(in crate::canonical_scene::store) trait CanonicalAuthoringControl {
    type Error: Error + Send + Sync + 'static;
    type Reservation;

    fn poll(&mut self) -> Result<(), Self::Error>;

    fn run_unit<R>(
        &mut self,
        work: SceneValidationWork,
        action: impl FnMut() -> R,
    ) -> Result<R, Self::Error>;

    fn run_copy_unit<R: Copy>(
        &mut self,
        work: SceneValidationWork,
        action: impl Fn() -> R + Copy,
    ) -> Result<R, Self::Error> {
        self.run_unit(work, action)
    }

    /// Runs one action whose conservative cancellation cost is independent of its work charge.
    /// Geometry preparation tracks that cost locally; the scoped adapter also forwards it to
    /// the operation's global cancellation frontier.
    fn run_copy_unit_with_cost<R: Copy>(
        &mut self,
        work: SceneValidationWork,
        _max_cost: u16,
        action: impl Fn() -> R + Copy,
    ) -> Result<R, Self::Error> {
        self.run_copy_unit(work, action)
    }

    fn reserve_scratch(&mut self, bytes: u64) -> Result<Self::Reservation, Self::Error>;

    fn validate_scratch(&mut self, reservation: &Self::Reservation) -> Result<(), Self::Error>;

    fn resize_scratch(
        &mut self,
        reservation: &mut Self::Reservation,
        required_bytes: u64,
    ) -> Result<(), Self::Error>;
}

/// Action-scoped adapter over the operation's numeric output execution.
///
/// Explicit validator polls delegate to the operation-owned checkpoint cadence. Validators retain
/// their scheduling shape without introducing a second work counter or permitting scratch work to
/// cross a pending cancellation checkpoint. The execution borrow stays inside the authoring
/// callback while reservations remain owned by the resulting private plans.
pub(in crate::canonical_scene::store) struct ScopedAuthoringControl<
    'borrow,
    'op,
    O,
    PP,
    U,
    P = StorePhaseKey,
    D = StoreDimensionKey,
> where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    execution: &'borrow mut StoreOutputExecution<'op, O, PP, U, P, D>,
}

impl<'borrow, 'op, O, PP, U, P, D> ScopedAuthoringControl<'borrow, 'op, O, PP, U, P, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    pub(in crate::canonical_scene::store) const fn new(
        execution: &'borrow mut StoreOutputExecution<'op, O, PP, U, P, D>,
    ) -> Self {
        Self { execution }
    }
}

impl<O, PP, U, P, D> CanonicalAuthoringControl for ScopedAuthoringControl<'_, '_, O, PP, U, P, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    type Error = StoreRuntimeError<P, D>;
    type Reservation = RetainedStoreReservation<O, P, D>;

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.execution.checkpoint().map_err(StoreRuntimeError::from)
    }

    fn run_unit<R>(
        &mut self,
        _work: SceneValidationWork,
        action: impl FnMut() -> R,
    ) -> Result<R, Self::Error> {
        self.execution
            .run_unit(action)
            .map_err(StoreRuntimeError::from)
    }

    fn run_copy_unit<R: Copy>(
        &mut self,
        _work: SceneValidationWork,
        action: impl Fn() -> R + Copy,
    ) -> Result<R, Self::Error> {
        self.execution
            .run_copy(1, action)
            .map_err(StoreRuntimeError::from)
    }

    fn run_copy_unit_with_cost<R: Copy>(
        &mut self,
        _work: SceneValidationWork,
        max_cost: u16,
        action: impl Fn() -> R + Copy,
    ) -> Result<R, Self::Error> {
        self.execution
            .run_copy(max_cost, action)
            .map_err(StoreRuntimeError::from)
    }

    fn reserve_scratch(&mut self, bytes: u64) -> Result<Self::Reservation, Self::Error> {
        self.execution
            .reserve(bytes, 0)
            .map_err(StoreRuntimeError::from)
    }

    fn validate_scratch(&mut self, reservation: &Self::Reservation) -> Result<(), Self::Error> {
        self.execution
            .validate_live_owner(reservation)
            .map_err(StoreRuntimeError::from)
    }

    fn resize_scratch(
        &mut self,
        reservation: &mut Self::Reservation,
        required_bytes: u64,
    ) -> Result<(), Self::Error> {
        self.execution
            .resize(reservation, required_bytes)
            .map_err(StoreRuntimeError::from)
    }
}
