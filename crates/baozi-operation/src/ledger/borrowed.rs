//! Short loans of the actual dynamic ledger fields.

use super::storage::StorageRef;
use super::work::WorkReadView;
use super::*;

pub(crate) struct LedgerReadView<'loan, O, P, D> {
    pub(super) identity: LedgerIdentity,
    pub(super) work: WorkReadView<'loan, D>,
    pub(super) storage: StorageRef<'loan, P, D>,
    pub(super) phases: &'loan [PhaseEntry<P>],
    #[cfg(test)]
    pub(super) operation_live_byte_limit: u64,
    pub(super) owner: PhantomData<fn() -> O>,
}

pub(crate) struct LedgerView<'loan, O, P, D> {
    #[cfg(test)]
    identity: LedgerIdentity,
    pub(super) work: WorkView<'loan, D>,
    pub(super) storage: ExclusiveStorage<'loan, O, P, D>,
}

impl<'loan, O, P, D> LedgerView<'loan, O, P, D> {
    pub(super) fn new(
        _identity: LedgerIdentity,
        work: WorkView<'loan, D>,
        storage: ExclusiveStorage<'loan, O, P, D>,
    ) -> Self {
        Self {
            #[cfg(test)]
            identity: _identity,
            work,
            storage,
        }
    }

    pub(crate) fn storage_view(&mut self) -> ExclusiveStorage<'_, O, P, D> {
        self.storage.reborrow()
    }

    pub(crate) fn charge_attempted_indexed<const N: usize>(
        &mut self,
        dimensions: [D; N],
        amounts: [u64; N],
        hints: [usize; N],
    ) -> Result<(), LedgerCause<D>>
    where
        D: Copy + Ord,
    {
        self.work
            .charge_attempted_indexed(dimensions, amounts, hints)
    }

    #[cfg(test)]
    pub(crate) fn as_read(&self) -> LedgerReadView<'_, O, P, D> {
        LedgerReadView {
            identity: self.identity,
            work: self.work.as_read(),
            storage: self.storage.state.as_read(),
            phases: self.storage.phases,
            operation_live_byte_limit: self.storage.operation_live_byte_limit,
            owner: PhantomData,
        }
    }

    #[cfg(test)]
    pub(crate) fn reborrow(&mut self) -> LedgerView<'_, O, P, D> {
        LedgerView::new(self.identity, self.work.reborrow(), self.storage.reborrow())
    }

    /// Binds keys, mode and roles before lending the original work; binding admits no work.
    #[cfg(test)]
    pub(crate) fn bind_internal_work<const N: usize>(
        self,
        dimensions: [D; N],
    ) -> Result<(ExclusiveWork<'loan, D>, WorkLayout<N>), LedgerCause<D>>
    where
        D: Copy + Ord,
    {
        let layout = self
            .work
            .as_read()
            .bind_layout(dimensions, WorkGrant::Ordinary)?;
        layout.validate_active(&self.work)?;
        Ok((
            ExclusiveWork {
                catalog: self.work.catalog,
                work: self.work,
            },
            layout,
        ))
    }

    pub(crate) fn into_internal(
        self,
    ) -> (InternalWork<'loan, D>, ExclusiveStorage<'loan, O, P, D>) {
        (InternalWork::new(self.work), self.storage)
    }

    pub(crate) fn into_exclusive(
        self,
    ) -> Result<super::exclusive::WorkAndStorage<'loan, O, P, D>, LedgerCause<D>> {
        self.check_work_quiescent()?;
        self.into_service()
    }

    /// Splits uniquely borrowed host services; actual work and final publication own quiescence.
    pub(crate) fn into_service(
        self,
    ) -> Result<super::exclusive::WorkAndStorage<'loan, O, P, D>, LedgerCause<D>> {
        self.work.as_read().ensure_active(WorkGrant::Ordinary)?;
        Ok((
            ExclusiveWork {
                catalog: self.work.catalog,
                work: self.work,
            },
            self.storage,
        ))
    }

    pub(crate) fn ensure_work_open(&self) -> Result<(), LedgerCause<D>> {
        self.work.as_read().ensure_ordinary_open()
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
            WorkMode::Ordinary => return Err(LedgerCause::InactiveLinearWorkPermit),
            WorkMode::OrdinarySealed | WorkMode::Closed => {
                self.work.header.mode = WorkMode::Closed;
            }
        }
        Ok(())
    }
}

impl<O, P: Copy + Ord, D: Copy + Ord> LedgerReadView<'_, O, P, D> {
    /// Checks reservation headroom under the live policy without reserving it.
    /// A later reservation still needs its ordinary failure containment if another owner wins a race.
    #[cfg(test)]
    pub(crate) fn preflight_reservation_batch(
        &self,
        phase: P,
        dimension: D,
        bytes: u64,
        reservation_count: NonZeroU64,
    ) -> Result<(), LedgerCause<D>>
    where
        O: OperationOwner,
        D: fmt::Debug,
    {
        let dimension_position = self
            .work
            .catalog
            .binary_search(&dimension)
            .map_err(|_| LedgerCause::UnknownDimension { dimension });
        let phase_position = self
            .phases
            .iter()
            .find(|entry| entry.phase == phase)
            .map(|entry| entry.state_position)
            .ok_or(LedgerCause::UnknownPhase);
        let storage = self.storage.read();
        Ledger::<O, P, D>::project_reservation_in(
            self.operation_live_byte_limit,
            &storage.view(),
            dimension,
            bytes,
            reservation_count,
            StorageAdmission::Ordinary,
            ReservationPositions {
                dimension: dimension_position,
                phase: phase_position,
            },
        )
        .map(drop)
    }

    #[cfg(test)]
    pub(crate) fn preflight_repeated_observed_batch<const N: usize>(
        &self,
        charges: &[(D, u64); N],
        repetitions: NonZeroU64,
    ) -> Result<(), LedgerCause<D>> {
        self.work.ensure_ordinary_open()?;
        self.work
            .bind_layout(charges.map(|(dimension, _)| dimension), WorkGrant::Ordinary)?
            .preflight_repeated_observed(
                self.work.catalog,
                self.work.rows,
                self.work.header,
                charges.map(|(_, amount)| amount),
                repetitions,
            )
    }

    #[cfg(test)]
    pub(crate) fn planning_state(&self) -> LedgerPlanningState {
        let storage = self.storage.read();
        let state = storage.view();
        LedgerPlanningState {
            current_live_bytes: state.current_live_bytes - state.retained_output_bytes,
            active_reservations: state.active_reservations - state.retained_output_reservations,
        }
    }

    pub(crate) fn identity(&self) -> LedgerIdentity {
        self.identity
    }

    pub(crate) fn check_work_quiescent(&self) -> Result<(), LedgerCause<D>> {
        self.work.check_quiescent()
    }

    #[cfg(test)]
    pub(crate) fn dimension_count(&self) -> usize {
        self.work.catalog.len()
    }

    pub(crate) fn dimension_evidence(
        &self,
        dimension: D,
    ) -> Result<DimensionSnapshot, LedgerCause<D>> {
        let position = self
            .work
            .catalog
            .binary_search(&dimension)
            .map_err(|_| LedgerCause::UnknownDimension { dimension })?;
        self.work.check_integrity()?;
        let storage = self.storage.read();
        Ok(dimension_snapshot(DimensionState::join(
            self.work.rows[position].state,
            storage.view().dimensions[position].state,
        )))
    }

    pub(crate) fn phase_evidence(&self, phase: P) -> Option<PhaseSnapshot> {
        let position = self
            .phases
            .iter()
            .find(|entry| entry.phase == phase)?
            .state_position;
        self.storage
            .read()
            .view()
            .phase_states
            .get(position)
            .copied()
            .map(phase_snapshot)
    }

    pub(crate) fn terminal_residue_cause(&self) -> Option<LedgerCause<D>> {
        let state = self.storage.read();
        let (dimension_staging_len, phase_staging_len) = state.snapshot_staging_lengths();
        self.work
            .check_integrity()
            .err()
            .or_else(|| {
                snapshot::SnapshotRows {
                    storage: state.view(),
                    phases: state.phases(),
                    work_rows: self.work.rows,
                    work_header: self.work.header,
                }
                .validate_final_shape(dimension_staging_len, phase_staging_len)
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

impl<O: OperationOwner, P: Copy + Ord, D: Copy + Ord + fmt::Debug> LedgerView<'_, O, P, D> {
    pub(crate) fn tighten_dimension_policy(
        &mut self,
        dimension: D,
        upper_bound: DimensionPolicy,
    ) -> Result<(), LedgerCause<D>> {
        let position = self
            .work
            .catalog
            .binary_search(&dimension)
            .map_err(|_| LedgerCause::UnknownDimension { dimension })?;
        let mut storage = self.storage.state.write();
        Ledger::<O, P, D>::tighten_policy_in(
            &mut self.work,
            &mut storage.view_mut(),
            position,
            dimension,
            upper_bound,
        )
    }

    pub(crate) fn charge_attempted(
        &mut self,
        dimension: D,
        amount: u64,
    ) -> Result<(), LedgerCause<D>> {
        self.ensure_work_open()?;
        let layout = self
            .work
            .as_read()
            .bind_layout([dimension], WorkGrant::Ordinary)?;
        layout.charge_attempted_in_order(&mut self.work, [amount])
    }

    pub(crate) fn charge_consumed(
        &mut self,
        dimension: D,
        amount: u64,
    ) -> Result<(), LedgerCause<D>> {
        self.ensure_work_open()?;
        let layout = self
            .work
            .as_read()
            .bind_layout([dimension], WorkGrant::Ordinary)?;
        layout.consume_observed_in_order(&mut self.work, [amount])
    }

    pub(crate) fn charge_observed_batch(
        &mut self,
        charges: &[(D, u64)],
    ) -> Result<(), LedgerCause<D>> {
        self.ensure_work_open()?;
        for &(dimension, amount) in charges {
            let layout = self
                .work
                .as_read()
                .bind_layout([dimension], WorkGrant::Ordinary)?;
            layout.charge_observed_ordered(&mut self.work, [amount])?;
        }
        Ok(())
    }

    pub(crate) fn charge_consumed_batch<const N: usize>(
        &mut self,
        charges: &[(D, u64); N],
    ) -> Result<(), LedgerCause<D>> {
        self.ensure_work_open()?;
        let mut previous = None;
        for &(dimension, _) in charges {
            let position = self
                .work
                .catalog
                .binary_search(&dimension)
                .map_err(|_| LedgerCause::UnknownDimension { dimension })?;
            if let Some((previous_position, previous_dimension)) = previous
                && position < previous_position
            {
                return Err(LedgerCause::ConsumedBatchOutOfOrder {
                    previous: previous_dimension,
                    dimension,
                });
            }
            previous = Some((position, dimension));
        }
        let layout = self
            .work
            .as_read()
            .bind_layout(charges.map(|(dimension, _)| dimension), WorkGrant::Ordinary)?;
        layout.consume_direct_atomic(&mut self.work, charges.map(|(_, amount)| amount))
    }

    pub(crate) fn reserve(
        &mut self,
        phase: P,
        dimension: D,
        bytes: u64,
    ) -> Result<LiveReservation<O, P, D>, LedgerCause<D>> {
        self.storage.reserve(phase, dimension, bytes)
    }
}
