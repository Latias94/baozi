//! Short reborrows of the actual invocation; neither view owns a numeric frame.
use super::*;

/// Restricted service authority over the same invocation's progress, evidence and storage.
/// Retained storage uses real Internal work; this is not an ordinary-storage-only view.
pub struct StoreInvocationServices<'loan, 'op, O, PP, U> {
    context: &'loan mut StoreInvocation<'op, O, PP, U>,
}

impl<'op, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> StoreInvocation<'op, O, PP, U> {
    pub(in crate::concrete_store) fn observation_live_bytes(
        &self,
        observation: crate::ledger::LedgerStorageObservation<'op, StorePhaseKey, StoreDimensionKey>,
    ) -> u64 {
        self.parts
            .ordinary
            .storage
            .observation_live_bytes(observation)
    }

    /// Borrows shared release evidence without lending any numeric work authority.
    pub fn storage_observation(
        &self,
        dimension: StoreDimensionKey,
    ) -> Result<StoreStorageObservation<'op>, StoreInvocationError> {
        if !self.domain.owns_dimension(dimension) {
            return Err(self.reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.ordinary.storage.storage_observation(dimension),
        )
        .map(|raw| StoreStorageObservation { raw })
    }

    pub fn services(&mut self) -> StoreInvocationServices<'_, 'op, O, PP, U> {
        StoreInvocationServices { context: self }
    }

    /// Reuses an invocation-bound layout without searching or borrowing a second numeric owner.
    pub fn charge_attempted_bound<const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError> {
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
    ) -> Result<(), StoreInvocationError> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.complete_observed(layout.raw, amounts),
        )
    }

    pub fn complete_direct_bound<const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.complete_direct(layout.raw, amounts),
        )
    }

    pub fn charge_observed_bound<const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.charge_observed(layout.raw, amounts),
        )
    }

    pub fn dimension_state(
        &self,
        dimension: StoreDimensionKey,
    ) -> Result<RetainedStoreDimensionState, StoreInvocationError> {
        if !self.domain.owns_dimension(dimension) {
            return Err(self.reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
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

impl<'op, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>
    StoreInvocationServices<'_, 'op, O, PP, U>
{
    pub fn checkpoint(&mut self) -> Result<(), StoreInvocationError> {
        self.context.checkpoint()
    }

    pub fn report_progress(
        &mut self,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
    ) -> Result<(), StoreInvocationError> {
        self.context.report_progress(phase, unit, completed, total)
    }

    pub fn ordinary_storage(&mut self) -> StoreOrdinaryStorage<'_, 'op, O, PP, U> {
        self.context.ordinary_storage()
    }

    pub fn failure_storage(&mut self) -> StoreFailureStorage<'_, 'op, O, PP, U> {
        self.context.failure_storage()
    }

    /// Normal retained evidence requires a running invocation.
    pub fn reserve_retained(
        &mut self,
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O>, StoreInvocationError> {
        self.context.running()?;
        if !self.context.domain.owns_phase(phase) {
            return Err(self
                .context
                .reject(StoreRuntimeError::ForeignPhaseDomain { phase }));
        }
        if !self.context.domain.owns_dimension(dimension) {
            return Err(self
                .context
                .reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
        self.context.checkpoint()?;
        self.context
            .retain_backing(phase, dimension, bytes, allocations)
    }

    pub fn resize(
        &self,
        reservation: &mut RetainedStoreReservation<O>,
        bytes: u64,
    ) -> Result<(), StoreInvocationError> {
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
        reservation: &RetainedStoreReservation<O>,
    ) -> Result<(), StoreInvocationError> {
        self.context.validate_live_owner(reservation)
    }

    /// Reclassifies the same live reservation through the existing atomic storage algorithm.
    pub fn transition(
        &self,
        reservation: &mut RetainedStoreReservation<O>,
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        bytes: u64,
    ) -> Result<(), StoreInvocationError> {
        if !self.context.domain.owns_phase(phase) {
            return Err(self
                .context
                .reject(StoreRuntimeError::ForeignPhaseDomain { phase }));
        }
        if !self.context.domain.owns_dimension(dimension) {
            return Err(self
                .context
                .reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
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
        dimensions: [StoreDimensionKey; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError> {
        self.context.running()?;
        for dimension in dimensions {
            if !self.context.domain.owns_dimension(dimension) {
                return Err(self
                    .context
                    .reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
            }
        }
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
        dimensions: [StoreDimensionKey; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError> {
        let layout = self.context.bind_work(dimensions)?;
        self.context.complete_observed_bound(layout, amounts)
    }

    pub fn complete_direct<const N: usize>(
        &mut self,
        dimensions: [StoreDimensionKey; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError> {
        let layout = self.context.bind_work(dimensions)?;
        self.context.complete_direct_bound(layout, amounts)
    }

    pub fn charge_observed<const N: usize>(
        &mut self,
        dimensions: [StoreDimensionKey; N],
        amounts: [u64; N],
    ) -> Result<(), StoreInvocationError> {
        let layout = self.context.bind_work(dimensions)?;
        self.context.charge_observed_bound(layout, amounts)
    }
}
