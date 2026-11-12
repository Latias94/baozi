//! Short loans of the original numerical rows and physical attribution state.

use super::storage::StorageRef;
use super::work::WorkReadView;
use super::*;

pub(crate) struct LedgerReadView<'loan, O, D> {
    pub(super) identity: LedgerIdentity,
    pub(super) work: WorkReadView<'loan, D>,
    pub(super) storage: StorageRef<'loan, D>,
    pub(super) owner: PhantomData<fn() -> O>,
}

pub(crate) struct LedgerView<'loan, O, D> {
    pub(super) work: WorkView<'loan, D>,
    pub(super) storage: ExclusiveStorage<'loan, O, D>,
}

impl<'loan, O, D> LedgerView<'loan, O, D> {
    pub(super) fn new(work: WorkView<'loan, D>, storage: ExclusiveStorage<'loan, O, D>) -> Self {
        Self { work, storage }
    }

    pub(crate) fn storage_view(&mut self) -> ExclusiveStorage<'_, O, D> {
        self.storage.reborrow()
    }

    pub(crate) fn into_internal(self) -> (InternalWork<'loan, D>, ExclusiveStorage<'loan, O, D>) {
        (InternalWork::new(self.work), self.storage)
    }

    pub(crate) fn into_exclusive(
        self,
    ) -> Result<super::exclusive::WorkAndStorage<'loan, O, D>, LedgerCause<D>> {
        self.check_work_quiescent()?;
        self.into_service()
    }

    pub(crate) fn into_service(
        self,
    ) -> Result<super::exclusive::WorkAndStorage<'loan, O, D>, LedgerCause<D>> {
        self.work.as_read().ensure_active()?;
        Ok((ExclusiveWork { work: self.work }, self.storage))
    }

    pub(crate) fn ensure_work_open(&self) -> Result<(), LedgerCause<D>> {
        self.work.as_read().ensure_ordinary_open()
    }

    pub(crate) fn validate_positions<const N: usize>(
        &self,
        positions: [usize; N],
    ) -> Result<(), LedgerCause<D>> {
        self.work.validate_positions(positions)
    }

    pub(crate) fn check_work_quiescent(&self) -> Result<(), LedgerCause<D>> {
        self.work.as_read().check_quiescent()
    }

    pub(crate) fn seal_ordinary_work(&mut self) -> Result<(), LedgerCause<D>> {
        self.check_work_quiescent()?;
        let mut storage = self.storage.state.write();
        if self.work.header.mode == WorkMode::Ordinary {
            if storage.publication == PublicationState::Open {
                storage.publication = PublicationState::Closing;
            }
            self.work.header.mode = WorkMode::OrdinarySealed;
        }
        Ok(())
    }

    pub(crate) fn close_work(&mut self) -> Result<(), LedgerCause<D>> {
        self.check_work_quiescent()?;
        match self.work.header.mode {
            WorkMode::Ordinary => Err(LedgerCause::InactiveLinearWorkPermit),
            WorkMode::OrdinarySealed | WorkMode::Closed => {
                self.work.header.mode = WorkMode::Closed;
                Ok(())
            }
        }
    }
}

impl<O, D: Copy> LedgerReadView<'_, O, D> {
    pub(crate) fn identity(&self) -> LedgerIdentity {
        self.identity
    }

    pub(crate) fn check_work_quiescent(&self) -> Result<(), LedgerCause<D>> {
        self.work.check_quiescent()
    }

    #[cfg(test)]
    pub(crate) fn dimension_evidence(
        &self,
        position: usize,
    ) -> Result<DimensionSnapshot, LedgerCause<D>> {
        self.work.check_integrity()?;
        let row = self
            .work
            .rows
            .get(position)
            .ok_or(LedgerCause::UnknownPosition { position })?;
        let storage = self.storage.read();
        let stored = storage
            .view()
            .dimensions
            .get(position)
            .ok_or(LedgerCause::FinalSnapshotShapeMismatch)?;
        Ok(dimension_snapshot(DimensionState::join(
            row.state,
            stored.state,
        )))
    }

    pub(crate) fn terminal_residue_cause(&self) -> Option<LedgerCause<D>> {
        let state = self.storage.read();
        self.work
            .check_integrity()
            .err()
            .or_else(|| {
                snapshot::validate_rows(
                    self.work.rows,
                    self.work.header,
                    state.view().dimensions.len(),
                    state.snapshot_staging_len(),
                )
                .err()
            })
            .or_else(|| {
                (state.current_live_bytes != 0).then_some(LedgerCause::LiveReservationsRemain {
                    bytes: state.current_live_bytes,
                })
            })
            .or_else(|| {
                (state.active_reservations != 0).then_some(LedgerCause::ActiveReservationsRemain {
                    count: state.active_reservations,
                })
            })
    }
}

impl<O: OperationOwner, D: Copy + fmt::Debug> LedgerView<'_, O, D> {
    #[cfg(test)]
    pub(crate) fn tighten_dimension_policy(
        &mut self,
        position: usize,
        upper_bound: DimensionPolicy,
    ) -> Result<(), LedgerCause<D>> {
        self.work.validate_positions([position])?;
        let dimension = self.work.rows[position].dimension;
        let mut storage = self.storage.state.write();
        Ledger::<O, D>::tighten_policy_in(
            &mut self.work,
            &mut storage.view_mut(),
            position,
            dimension,
            upper_bound,
        )
    }

    pub(crate) fn charge_attempted<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.work.charge_attempted(positions, amounts)
    }

    #[cfg(test)]
    pub(crate) fn reserve(
        &mut self,
        position: usize,
        bytes: u64,
    ) -> Result<LiveReservation<O, D>, LedgerCause<D>> {
        self.storage.reserve(position, bytes)
    }
}
