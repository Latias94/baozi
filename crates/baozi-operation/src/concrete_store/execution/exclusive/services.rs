//! Short reborrows of the actual invocation; neither view owns a numeric frame.
use super::*;

/// Restricted service authority over the same invocation's progress, evidence and storage.
/// Retained storage uses real Internal work; this is not an ordinary-storage-only view.
pub struct StoreInvocationServices<'loan, 'op, O, PP, U, D> {
    context: &'loan mut StoreInvocation<'op, O, PP, U, D>,
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreInvocation<'op, O, PP, U, D>
{
    pub(in crate::concrete_store) fn observation_live_bytes(
        &self,
        observation: crate::ledger::LedgerStorageObservation<'op, D>,
    ) -> u64 {
        self.parts
            .ordinary
            .storage
            .observation_live_bytes(observation)
    }

    /// Borrows shared release evidence without lending any numeric work authority.
    pub fn storage_observation(
        &self,
        dimension: usize,
    ) -> Result<StoreStorageObservation<'op, D>, StoreInvocationError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.ordinary.storage.storage_observation(dimension),
        )
        .map(|raw| StoreStorageObservation { raw })
    }

    pub fn services(&mut self) -> StoreInvocationServices<'_, 'op, O, PP, U, D> {
        StoreInvocationServices { context: self }
    }

    /// Charges the selected rows on the original work owner.
    pub fn charge_attempted<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        self.running()?;
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.charge_attempted(positions, amounts),
        )
    }

    /// Physical completion remains recordable after an earlier cause, as for the original group.
    pub fn complete_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.complete_observed(positions, amounts),
        )
    }

    pub fn complete_direct<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.complete_direct(positions, amounts),
        )
    }

    pub fn charge_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.charge_observed(positions, amounts),
        )
    }

    pub fn dimension_state(
        &self,
        dimension: usize,
    ) -> Result<RetainedStoreDimensionState, StoreInvocationError<D>> {
        let snapshot = runtime_ledger(
            self.parts.ordinary.failure,
            self.parts
                .work
                .dimension_evidence(&self.parts.ordinary.storage, dimension),
        )?;
        Ok(RetainedStoreDimensionState {
            attempted: snapshot.attempted(),
            consumed: snapshot.consumed(),
            live_bytes: snapshot.current_live_bytes(),
        })
    }
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreInvocationServices<'_, 'op, O, PP, U, D>
{
    pub fn checkpoint(&mut self) -> Result<(), StoreInvocationError<D>> {
        self.context.checkpoint()
    }

    pub fn report_progress(
        &mut self,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.report_progress(phase, unit, completed, total)
    }

    pub fn ordinary_storage(&mut self) -> StoreOrdinaryStorage<'_, 'op, O, PP, U, D> {
        self.context.ordinary_storage()
    }

    pub fn failure_storage(&mut self) -> StoreFailureStorage<'_, 'op, O, PP, U, D> {
        self.context.failure_storage()
    }

    /// Normal retained evidence requires a running invocation.
    pub fn reserve_retained(
        &mut self,

        dimension: usize,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreInvocationError<D>> {
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .ordinary
                .storage
                .validate_position(dimension),
        )?;
        self.context.running()?;
        self.context.checkpoint()?;
        self.context.retain_backing(dimension, bytes, allocations)
    }

    pub fn resize(
        &self,
        reservation: &mut RetainedStoreReservation<O, D>,
        bytes: u64,
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.running()?;
        resize_store_reservation(
            &self.context.parts.ordinary.storage,
            self.context.parts.ordinary.failure,
            reservation,
            bytes,
        )
    }

    pub fn validate_live_owner(
        &self,
        reservation: &RetainedStoreReservation<O, D>,
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.validate_live_owner(reservation)
    }

    pub fn charge_attempted<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.charge_attempted(positions, amounts)
    }

    pub fn complete_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.complete_observed(positions, amounts)
    }

    pub fn complete_direct<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.complete_direct(positions, amounts)
    }

    pub fn charge_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.charge_observed(positions, amounts)
    }
}
