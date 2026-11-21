//! Exclusive work loans and independent storage release share one original ledger.
use super::*;

pub(crate) struct ExclusiveWork<'op, D> {
    pub(crate) work: work::WorkView<'op, D>,
}

pub(crate) struct ExclusiveStorage<'op, O, D> {
    pub(super) state: StorageOwner<'op>,
    pub(super) operation_live_byte_limit: u64,
    owner: PhantomData<fn() -> (O, D)>,
}

impl<'op, O, D> ExclusiveStorage<'op, O, D> {
    pub(super) fn new(state: StorageOwner<'op>, operation_live_byte_limit: u64) -> Self {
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
    pub(crate) fn test_shared_probe(&self) -> Option<LedgerTestProbe> {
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
    pub(crate) fn rows(&self) -> &[WorkEntry<D>] {
        self.work.rows
    }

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
        let work_row = &self.work.rows[position];
        let stored = storage.state.read();
        Ok(DimensionState::join(
            work_row.state,
            stored.view().dimension_state(work_row.storage_slot)?,
        ))
    }
    pub(crate) fn tighten_policy<O: OperationOwner>(
        &mut self,
        storage: &mut ExclusiveStorage<'_, O, D>,
        position: usize,
        policy: DimensionPolicy,
        outstanding: u64,
    ) -> Result<(), LedgerCause<D>> {
        self.validate_positions([position])?;
        let mut storage = storage.state.write();
        Ledger::<O, D>::tighten_policy_in(
            &mut self.work,
            &mut storage.view_mut(),
            position,
            policy,
            outstanding,
        )
    }
    pub(crate) fn counters(&self, position: usize) -> Result<(u64, u64), LedgerCause<D>> {
        self.validate_positions([position])?;
        let state = self.work.rows[position].state;
        Ok((state.attempted, state.consumed))
    }
}

impl<'op, O: OperationOwner, D: Copy + fmt::Debug> ExclusiveStorage<'op, O, D> {
    pub(crate) fn validate_live_owner(
        &self,
        reservation: &LiveReservation<O, D>,
    ) -> Result<(), LedgerCause<D>> {
        self.validate_attribution(&reservation.core.attribution)
    }

    pub(crate) fn validate_attribution(
        &self,
        attribution: &RetainedStorageAttribution,
    ) -> Result<(), LedgerCause<D>> {
        Ledger::<O, D>::check_attribution_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            attribution,
        )
    }
    pub(crate) fn reserve(
        &mut self,
        work_rows: &[WorkEntry<D>],
        position: usize,
        bytes: u64,
    ) -> Result<LiveReservation<O, D>, LedgerCause<D>> {
        Ledger::<O, D>::reserve_selected_core(
            self.state.reborrow(),
            work_rows,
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

    pub(crate) fn merge_retained_into(
        &self,
        work_rows: &[WorkEntry<D>],
        source: &mut RetainedStorageAttribution,
        root: &mut Option<LiveReservation<O, D>>,
        position: usize,
    ) -> Result<(), LedgerCause<D>> {
        Ledger::<O, D>::merge_retained_core_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            work_rows,
            source,
            root,
            position,
        )
    }
}
