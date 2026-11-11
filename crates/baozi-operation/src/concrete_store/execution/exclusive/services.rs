//! Short reborrows of the actual invocation; neither view owns a numeric frame.
use super::*;

/// Restricted service authority over the same invocation's progress, evidence and storage.
/// Retained storage uses real Internal work; this is not an ordinary-storage-only view.
pub struct StoreInvocationServices<'loan, 'op, O, PP, U, P = StorePhaseKey, D = StoreDimensionKey> {
    context: &'loan mut StoreInvocation<'op, O, PP, U, P, D>,
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> StoreInvocation<'op, O, PP, U, P, D>
{
    pub(in crate::concrete_store) fn observation_live_bytes(
        &self,
        observation: crate::ledger::LedgerStorageObservation<'op, P, D>,
    ) -> u64 {
        self.parts
            .ordinary
            .storage
            .observation_live_bytes(observation)
    }

    /// Borrows shared release evidence without lending any numeric work authority.
    pub fn storage_observation(
        &self,
        dimension: D,
    ) -> Result<StoreStorageObservation<'op, P, D>, StoreInvocationError<P, D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.ordinary.storage.storage_observation(dimension),
        )
        .map(|raw| StoreStorageObservation { raw })
    }

    pub fn services(&mut self) -> StoreInvocationServices<'_, 'op, O, PP, U, P, D> {
        StoreInvocationServices { context: self }
    }

    /// Reuses an invocation-bound layout without searching or borrowing a second numeric owner.
    pub fn charge_attempted_bound<const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        self.running()?;
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.charge_attempted(layout.raw, amounts),
        )
    }

    /// Physical completion remains recordable after an earlier cause, as for the original group.
    pub fn complete_observed_bound<const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.complete_observed(layout.raw, amounts),
        )
    }

    pub fn complete_direct_bound<const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.complete_direct(layout.raw, amounts),
        )
    }

    pub fn charge_observed_bound<const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.charge_observed(layout.raw, amounts),
        )
    }

    pub fn dimension_state(
        &self,
        dimension: D,
    ) -> Result<RetainedStoreDimensionState, StoreInvocationError<P, D>> {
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
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> StoreInvocationServices<'_, 'op, O, PP, U, P, D>
{
    pub fn checkpoint(&mut self) -> Result<(), StoreInvocationError<P, D>> {
        self.context.checkpoint()
    }

    pub fn report_progress(
        &mut self,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
    ) -> Result<(), StoreInvocationError<P, D>> {
        self.context.report_progress(phase, unit, completed, total)
    }

    pub fn ordinary_storage(&mut self) -> StoreOrdinaryStorage<'_, 'op, O, PP, U, P, D> {
        self.context.ordinary_storage()
    }

    pub fn failure_storage(&mut self) -> StoreFailureStorage<'_, 'op, O, PP, U, P, D> {
        self.context.failure_storage()
    }

    /// Normal retained evidence requires a running invocation.
    pub fn reserve_retained(
        &mut self,
        phase: P,
        dimension: D,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, P, D>, StoreInvocationError<P, D>> {
        self.context.running()?;
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .ordinary
                .storage
                .validate_labels(phase, dimension),
        )?;
        self.context.checkpoint()?;
        self.context
            .retain_backing(phase, dimension, bytes, allocations)
    }

    pub fn resize(
        &self,
        reservation: &mut RetainedStoreReservation<O, P, D>,
        bytes: u64,
    ) -> Result<(), StoreInvocationError<P, D>> {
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
        reservation: &RetainedStoreReservation<O, P, D>,
    ) -> Result<(), StoreInvocationError<P, D>> {
        self.context.validate_live_owner(reservation)
    }

    /// Reclassifies the same live reservation through the existing atomic storage algorithm.
    pub fn transition(
        &self,
        reservation: &mut RetainedStoreReservation<O, P, D>,
        phase: P,
        dimension: D,
        bytes: u64,
    ) -> Result<(), StoreInvocationError<P, D>> {
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .ordinary
                .storage
                .validate_labels(phase, dimension),
        )?;
        if reservation
            .physical
            .as_ref()
            .is_some_and(|lease| bytes > lease.admitted_bytes())
        {
            return Err(self
                .context
                .reject(StoreRuntimeError::ConstructionInvariantUnverified));
        }
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context.parts.ordinary.storage.transition(
                &mut reservation.raw,
                phase,
                dimension,
                bytes,
            ),
        )?;
        if let Some(physical) = &mut reservation.physical {
            physical
                .shrink_to(bytes)
                .map_err(|cause| map_writer_error(&RetainedWriterError::Physical(cause)))?;
        }
        Ok(())
    }

    pub fn charge_attempted<const N: usize>(
        &mut self,
        dimensions: [D; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        self.context.running()?;
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .work
                .charge_attempted_dimensions(dimensions, amounts),
        )
    }

    pub fn complete_observed<const N: usize>(
        &mut self,
        dimensions: [D; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        let layout = self.context.bind_work(dimensions)?;
        self.context.complete_observed_bound(layout, amounts)
    }

    pub fn complete_direct<const N: usize>(
        &mut self,
        dimensions: [D; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        let layout = self.context.bind_work(dimensions)?;
        self.context.complete_direct_bound(layout, amounts)
    }

    pub fn charge_observed<const N: usize>(
        &mut self,
        dimensions: [D; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError<P, D>> {
        let layout = self.context.bind_work(dimensions)?;
        self.context.charge_observed_bound(layout, amounts)
    }
}
