//! Exclusive work loans and independent storage release share one original ledger.
use super::*;

pub(crate) struct ExclusiveWork<'op, D> {
    pub(crate) work: work::WorkView<'op, D>,
}

pub(crate) struct ExclusiveStorage<'op, O, D> {
    pub(super) state: StorageOwner<'op, D>,
    pub(super) operation_live_byte_limit: u64,
    owner: PhantomData<fn() -> O>,
}

impl<'op, O, D> ExclusiveStorage<'op, O, D> {
    pub(super) fn new(state: StorageOwner<'op, D>, operation_live_byte_limit: u64) -> Self {
        Self {
            state,
            operation_live_byte_limit,
            owner: PhantomData,
        }
    }

    pub(crate) fn reborrow(&mut self) -> ExclusiveStorage<'_, O, D> {
        ExclusiveStorage {
            state: self.state.reborrow(),
            operation_live_byte_limit: self.operation_live_byte_limit,
            owner: PhantomData,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_shared_probe(&self) -> Option<LedgerTestProbe<D>> {
        self.state.shared().map(|state| LedgerTestProbe {
            state: Arc::downgrade(state),
        })
    }

    pub(crate) fn try_grow_progress<T>(
        &mut self,
        values: &mut Vec<T>,
        desired_capacity: usize,
        retained_bytes: &mut u64,
    ) -> Result<(), LedgerEvidenceError> {
        evidence::try_grow_selected_evidence_vec(
            self.state.reborrow(),
            values,
            desired_capacity,
            retained_bytes,
            LedgerEvidencePurpose::Progress,
        )
    }
}

pub(super) type WorkAndStorage<'op, O, D> = (ExclusiveWork<'op, D>, ExclusiveStorage<'op, O, D>);

impl<O, D> Ledger<O, D> {
    pub(crate) fn as_read(&self) -> LedgerReadView<'_, O, D> {
        LedgerReadView {
            identity: self.identity,
            work: self.work.as_read(),
            storage: storage::StorageRef(&self.state),
            owner: PhantomData,
        }
    }
}

impl<O: OperationOwner, D: Copy + fmt::Debug> Ledger<O, D> {
    pub(crate) fn view(&mut self) -> LedgerView<'_, O, D> {
        LedgerView::new(
            self.work.view(),
            ExclusiveStorage::new(
                StorageOwner(&mut self.state),
                self.operation_live_byte_limit,
            ),
        )
    }
}

impl<D: Copy + fmt::Debug> ExclusiveWork<'_, D> {
    pub(crate) fn validate_positions<const N: usize>(
        &self,
        positions: [usize; N],
    ) -> Result<(), LedgerCause<D>> {
        self.work.validate_positions(positions)
    }
    pub(crate) fn charge_attempted<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.work.charge_attempted(positions, amounts)
    }
    pub(crate) fn complete_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.work.complete_observed(positions, amounts)
    }
    pub(crate) fn complete_direct<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.work.complete_direct(positions, amounts)
    }
    pub(crate) fn charge_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.work.charge_observed(positions, amounts)
    }
    pub(crate) fn dimension_state<O: OperationOwner>(
        &self,
        storage: &ExclusiveStorage<'_, O, D>,
        position: usize,
    ) -> Result<DimensionState, LedgerCause<D>> {
        self.validate_positions([position])?;
        let stored = storage.state.read();
        Ok(DimensionState::join(
            self.work.rows[position].state,
            stored.view().dimensions[position].state,
        ))
    }
    pub(crate) fn check_quiescent(&self) -> Result<(), LedgerCause<D>> {
        self.work.as_read().check_quiescent()
    }
    pub(crate) fn tighten_policy<O: OperationOwner>(
        &mut self,
        storage: &mut ExclusiveStorage<'_, O, D>,
        position: usize,
        policy: DimensionPolicy,
    ) -> Result<(), LedgerCause<D>> {
        self.validate_positions([position])?;
        let dimension = self.work.rows[position].dimension;
        let mut storage = storage.state.write();
        Ledger::<O, D>::tighten_policy_in(
            &mut self.work,
            &mut storage.view_mut(),
            position,
            dimension,
            policy,
        )
    }
    pub(crate) fn counters(&self, position: usize) -> Result<(u64, u64, u64), LedgerCause<D>> {
        self.validate_positions([position])?;
        let state = self.work.rows[position].state;
        Ok((state.attempted, state.consumed, state.pending_consumed))
    }
    pub(crate) fn tighten_work_limit<O: OperationOwner>(
        &mut self,
        storage: &mut ExclusiveStorage<'_, O, D>,
        position: usize,
        maximum: u64,
    ) -> Result<(), LedgerCause<D>> {
        self.validate_positions([position])?;
        let live_byte_limit = storage.state.read().view().dimensions[position]
            .policy
            .live_byte_limit;
        self.tighten_policy(
            storage,
            position,
            DimensionPolicy {
                attempted_limit: maximum,
                consumed_limit: maximum,
                live_byte_limit,
            },
        )
    }
}

impl<'op, O: OperationOwner, D: Copy + fmt::Debug> ExclusiveStorage<'op, O, D> {
    pub(crate) fn storage_observation(
        &self,
        position: usize,
    ) -> Result<LedgerStorageObservation<'op, D>, LedgerCause<D>> {
        self.validate_position(position)?;
        Ok(LedgerStorageObservation {
            position,
            local: PhantomData,
        })
    }
    pub(crate) fn observation_live_bytes(
        &self,
        observation: LedgerStorageObservation<'_, D>,
    ) -> u64 {
        self.state.read().view().dimensions[observation.position]
            .state
            .current_live_bytes
    }
    pub(crate) fn validate_live_owner(
        &self,
        reservation: &LiveReservation<O, D>,
    ) -> Result<(), LedgerCause<D>> {
        Ledger::<O, D>::check_reservation_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            reservation,
        )
    }
    pub(crate) fn validate_position(&self, position: usize) -> Result<(), LedgerCause<D>> {
        if position < self.state.read().view().dimensions.len() {
            Ok(())
        } else {
            Err(LedgerCause::UnknownPosition { position })
        }
    }
    pub(crate) fn reserve(
        &mut self,
        position: usize,
        bytes: u64,
    ) -> Result<LiveReservation<O, D>, LedgerCause<D>> {
        Ledger::<O, D>::reserve_selected_core(
            self.state.reborrow(),
            self.operation_live_byte_limit,
            position,
            bytes,
        )
        .map(|core| LiveReservation { core })
    }
    pub(crate) fn resize(
        &self,
        reservation: &mut LiveReservation<O, D>,
        bytes: u64,
    ) -> Result<(), LedgerCause<D>> {
        self.validate_live_owner(reservation)?;
        Ledger::<O, D>::resize_core_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            self.operation_live_byte_limit,
            &mut reservation.core,
            bytes,
        )
    }
}
