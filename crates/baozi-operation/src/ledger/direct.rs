use super::*;

impl<O, P, D> Ledger<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord + fmt::Debug,
{
    /// Checks terminal obligations and output admission without changing the ledger.
    /// Completion repeats these checks under its own storage guard after final callbacks.
    pub(crate) fn check_direct_output(
        &self,
        output: Option<(D, u64)>,
    ) -> Result<(), LedgerCause<D>> {
        check_direct_output_commitment(&self.state.read(), &self.work, &self.work_catalog, output)
            .map(|_| ())
    }

    /// Completes the numerical owner after final control, generation and account eligibility.
    ///
    /// `Some` additionally commits the supplied dimension; `None` needs no separate counter
    /// commitment. Both retire only attribution already classified by real retained owners.
    /// The consuming session records its actual output separately and destroys this ledger before
    /// those owners can drop their weak rollback attributions; physical leases stay allocation-bound.
    pub(crate) fn finish_direct_output(
        &mut self,
        output: Option<(D, u64)>,
    ) -> Result<(), LedgerCause<D>> {
        let mut state = self.state.write();
        let commitment =
            check_direct_output_commitment(&state, &self.work, &self.work_catalog, output)?;

        if let Some((position, committed, canonical)) = commitment {
            state.dimensions[position].state.committed = committed;
            state.dimensions[position].state.committed_canonical_output = canonical;
        }
        release_retained_output_attributions(&mut state.view_mut());
        state.publication = PublicationState::Published;
        self.work.header.mode = WorkMode::Closed;
        Ok(())
    }
}

fn check_direct_output_commitment<P, D: Copy + Ord>(
    state: &LedgerState<P, D>,
    work: &WorkState<D>,
    catalog: &[D],
    output: Option<(D, u64)>,
) -> Result<Option<(usize, u64, u64)>, LedgerCause<D>> {
    let output = match output {
        Some((dimension, amount)) => {
            let position = catalog
                .binary_search(&dimension)
                .map_err(|_| LedgerCause::UnknownDimension { dimension })?;
            Some((position, dimension, amount))
        }
        None => None,
    };
    work.check_integrity(catalog.len())?;
    validate_final_snapshot_shape(state, work)?;
    match state.publication {
        PublicationState::Open | PublicationState::Closing => {}
        PublicationState::Pending | PublicationState::TerminalQualified => {
            return Err(LedgerCause::PendingPublicationsRemain);
        }
        PublicationState::Published => return Err(LedgerCause::PublicationAlreadyCompleted),
    }
    let temporary_bytes = state
        .current_live_bytes
        .checked_sub(state.retained_output_bytes)
        .ok_or(LedgerCause::FinalSnapshotShapeMismatch)?;
    if temporary_bytes != 0 {
        return Err(LedgerCause::LiveReservationsRemain {
            bytes: temporary_bytes,
        });
    }
    let temporary_reservations = state
        .active_reservations
        .checked_sub(state.retained_output_reservations)
        .ok_or(LedgerCause::FinalSnapshotShapeMismatch)?;
    if temporary_reservations != 0 {
        return Err(LedgerCause::ActiveReservationsRemain {
            count: temporary_reservations,
        });
    }
    for entry in &state.dimensions {
        if entry.state.pending_publication != 0 {
            return Err(LedgerCause::PendingPublicationsRemain);
        }
        if entry.state.current_live_bytes != entry.state.retained_output_bytes {
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
    }
    if state
        .phase_states
        .iter()
        .any(|phase| phase.current_live_bytes != phase.retained_output_bytes)
    {
        return Err(LedgerCause::FinalSnapshotShapeMismatch);
    }
    match output {
        Some((position, dimension, amount)) => {
            let entry = &state.dimensions[position];
            let overflow = || LedgerCause::ArithmeticOverflow {
                class: CounterClass::Committed,
                dimension,
            };
            let committed = entry
                .state
                .committed
                .checked_add(amount)
                .ok_or_else(overflow)?;
            let canonical = entry
                .state
                .committed_canonical_output
                .checked_add(amount)
                .ok_or_else(overflow)?;
            if committed > entry.policy.committed_limit {
                return Err(LedgerCause::LimitExceeded {
                    class: CounterClass::Committed,
                    dimension,
                    value: committed,
                    limit: entry.policy.committed_limit,
                });
            }
            if canonical > committed {
                return Err(LedgerCause::FinalSnapshotShapeMismatch);
            }
            Ok(Some((position, committed, canonical)))
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retained::{
        AdmittedShareWork, PhysicalStorageAccount, PhysicalStorageAccountFactory,
        PhysicalStorageAccountLimits, RetainedStorage, reserve_exclusive_backing,
    };

    struct Owner;

    impl OperationOwner for Owner {}

    const BUILD: u8 = 1;
    const BYTES: u8 = 1;
    const SCENES: u8 = 2;

    fn ledger(output_limit: u64) -> Ledger<Owner, u8, u8> {
        Ledger::try_new(
            LedgerLimits::new(
                4096,
                [
                    (BYTES, DimensionPolicy::reservable_bytes(8, 8, 0, 4096)),
                    (SCENES, DimensionPolicy::counter(8, 8, output_limit)),
                ],
            )
            .unwrap(),
            &[BUILD],
        )
        .unwrap()
    }

    // Physical-lifetime fixtures do not exercise the separately tested share-work adapter.
    struct FixtureShare;

    impl AdmittedShareWork<u8> for FixtureShare {
        fn complete_reference_clone(&mut self) -> Result<(), LedgerCause<u8>> {
            Ok(())
        }

        fn complete_typed_handle(self) -> Result<(), LedgerCause<u8>> {
            Ok(())
        }

        fn finish_partial(self) -> Result<(), LedgerCause<u8>> {
            Ok(())
        }
    }

    #[allow(
        clippy::result_large_err,
        reason = "the fixture uses the existing allocation-free retained writer error"
    )]
    fn retained_output(
        ledger: &mut Ledger<Owner, u8, u8>,
        account: &PhysicalStorageAccount,
    ) -> (RetainedStorage<Vec<u8>>, LiveReservation<Owner, u8, u8>) {
        let mut view = ledger.view();
        let (mut attribution, lease) = reserve_exclusive_backing(
            &mut view.storage_view(),
            account,
            BUILD,
            BYTES,
            7,
            1,
            || Ok(FixtureShare),
        )
        .unwrap();
        let storage = lease.bind(vec![42; 7]);
        attribution.retain_for_output().unwrap();
        (storage, attribution)
    }

    fn account() -> PhysicalStorageAccount {
        PhysicalStorageAccountFactory::try_new_for_live_accounts(NonZeroU64::MIN)
            .unwrap()
            .try_create_account(PhysicalStorageAccountLimits::new(4096, 8).unwrap())
            .unwrap()
    }

    fn assert_rejected_unchanged(
        ledger: &mut Ledger<Owner, u8, u8>,
        output: Option<(u8, u64)>,
        cause: LedgerCause<u8>,
    ) {
        let full_state = format!("{:?}", &*ledger.state.read());
        let dimensions = [BYTES, SCENES].map(|key| ledger.dimension_evidence(key).unwrap());
        let work = [ledger.work.rows[0].state, ledger.work.rows[1].state];
        let phase = ledger.phase_evidence(BUILD).unwrap();
        let header = {
            let state = ledger.state.read();
            (
                state.current_live_bytes,
                state.active_reservations,
                state.retained_output_bytes,
                state.retained_output_reservations,
                state.publication,
                ledger.work.header.mode,
                ledger.work.header.open_envelopes,
                ledger.work.header.producer_open,
                ledger.work.header.protected_open,
                ledger.work.header.protected_dimension,
                ledger.work.header.integrity_fault,
            )
        };
        assert_eq!(ledger.check_direct_output(output), Err(cause.clone()));
        assert_eq!(format!("{:?}", &*ledger.state.read()), full_state);
        assert_eq!(ledger.finish_direct_output(output), Err(cause));
        assert_eq!(format!("{:?}", &*ledger.state.read()), full_state);
        assert_eq!(
            [BYTES, SCENES].map(|key| ledger.dimension_evidence(key).unwrap()),
            dimensions
        );
        assert_eq!(ledger.phase_evidence(BUILD), Some(phase));
        assert_eq!([ledger.work.rows[0].state, ledger.work.rows[1].state], work);
        let state = ledger.state.read();
        assert_eq!(
            (
                state.current_live_bytes,
                state.active_reservations,
                state.retained_output_bytes,
                state.retained_output_reservations,
                state.publication,
                ledger.work.header.mode,
                ledger.work.header.open_envelopes,
                ledger.work.header.producer_open,
                ledger.work.header.protected_open,
                ledger.work.header.protected_dimension,
                ledger.work.header.integrity_fault,
            ),
            header
        );
        assert_eq!(state.dimensions[0].state.retained_output_bytes, 7);
        assert_eq!(state.phase_states[0].retained_output_bytes, 7);
    }

    #[test]
    fn success_commits_one_scene_and_retires_attribution_without_releasing_physical_storage() {
        let mut ledger = ledger(1);
        let account = account();
        let output = retained_output(&mut ledger, &account);
        ledger.charge_attempted(SCENES, 2).unwrap();
        ledger.charge_consumed(SCENES, 2).unwrap();
        ledger.seal_ordinary_work().unwrap();
        let before_check = format!("{:?}", &*ledger.state.read());
        assert_eq!(ledger.check_direct_output(Some((SCENES, 1))), Ok(()));
        assert_eq!(format!("{:?}", &*ledger.state.read()), before_check);
        assert_eq!(ledger.work.header.mode, WorkMode::OrdinarySealed);
        ledger.close_work().unwrap();
        let physical = account.snapshot();
        let probe = ledger.test_shared_probe();

        ledger.finish_direct_output(Some((SCENES, 1))).unwrap();

        assert_eq!(account.snapshot(), physical);
        assert_eq!(physical.live_retained_bytes(), 7);
        assert_eq!(physical.live_retained_allocations(), 1);
        assert_eq!(output.0.as_ref(), &[42; 7]);
        assert_eq!(probe.current_live_bytes(), 0);
        assert_eq!(probe.active_reservations(), 0);
        let (snapshot, cause) = ledger.take_terminal_snapshot(0);
        assert_eq!(cause, None);
        let scenes = snapshot.dimension(SCENES).unwrap();
        assert_eq!(scenes.attempted(), 2);
        assert_eq!(scenes.consumed(), 2);
        assert_eq!(scenes.committed(), 1);
        assert_eq!(scenes.committed_canonical_output(), 1);
        assert_eq!(scenes.published_outcome_evidence(), 0);
        assert_eq!(snapshot.current_live_bytes(), 0);
        assert_eq!(snapshot.active_reservations(), 0);
        assert_eq!(snapshot.peak_live_bytes(), 7);
        assert_eq!(snapshot.phase(BUILD).unwrap().current_live_bytes(), 0);
        drop(ledger);
        drop(output);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }

    #[test]
    fn failure_retires_real_report_storage_attribution_with_zero_scene_commitments() {
        let mut ledger = ledger(0);
        let account = account();
        let report = retained_output(&mut ledger, &account);
        let physical = account.snapshot();

        ledger.finish_direct_output(None).unwrap();

        let (snapshot, cause) = ledger.take_terminal_snapshot(0);
        assert_eq!(cause, None);
        let scenes = snapshot.dimension(SCENES).unwrap();
        assert_eq!(scenes.committed(), 0);
        assert_eq!(scenes.committed_canonical_output(), 0);
        assert_eq!(scenes.published_outcome_evidence(), 0);
        assert_eq!(snapshot.current_live_bytes(), 0);
        assert_eq!(snapshot.active_reservations(), 0);
        assert_eq!(account.snapshot(), physical);
        assert_eq!(report.0.as_ref(), &[42; 7]);
        drop(ledger);
        drop(report);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }

    #[test]
    fn temporary_live_bytes_and_zero_byte_capabilities_reject_without_mutation() {
        for bytes in [0, 1] {
            for output in [None, Some((SCENES, 1))] {
                let mut ledger = ledger(1);
                let account = account();
                let retained = retained_output(&mut ledger, &account);
                let temporary = ledger.reserve(BUILD, BYTES, bytes).unwrap();
                let cause = if bytes == 0 {
                    LedgerCause::ActiveReservationsRemain { count: 1 }
                } else {
                    LedgerCause::LiveReservationsRemain { bytes: 1 }
                };
                assert_rejected_unchanged(&mut ledger, output, cause);
                drop(temporary);
                drop(retained);
            }
        }
    }

    #[test]
    fn outstanding_work_rejects_even_after_its_remaining_amount_reaches_zero() {
        for complete in [false, true] {
            let mut ledger = ledger(1);
            let account = account();
            let retained = retained_output(&mut ledger, &account);
            let (layout, mut frame) = {
                let mut work = ledger.work.view(&ledger.work_catalog);
                let layout = work
                    .as_read()
                    .bind_layout([SCENES], WorkGrant::Ordinary)
                    .unwrap();
                let frame = layout
                    .admit_observed(&mut work, [1], WorkLane::Producer)
                    .unwrap();
                (layout, frame)
            };
            if complete {
                frame
                    .complete_batch_with_outcome(
                        &layout,
                        &mut ledger.work.view(&ledger.work_catalog),
                        [1],
                    )
                    .into_result()
                    .unwrap();
            }
            for output in [None, Some((SCENES, 1))] {
                assert_rejected_unchanged(
                    &mut ledger,
                    output,
                    LedgerCause::OutstandingLinearWorkPermits { count: 1 },
                );
            }
            frame
                .resolve(&layout, &mut ledger.work.view(&ledger.work_catalog), false)
                .unwrap();
            drop(retained);
        }
    }

    #[test]
    fn pending_publication_rejects_without_retiring_retained_attribution() {
        for output in [None, Some((SCENES, 1))] {
            let mut ledger = ledger(1);
            let account = account();
            let retained = retained_output(&mut ledger, &account);
            for state in [
                PublicationState::Pending,
                PublicationState::TerminalQualified,
            ] {
                ledger.state.write().publication = state;
                assert_rejected_unchanged(
                    &mut ledger,
                    output,
                    LedgerCause::PendingPublicationsRemain,
                );
            }
            ledger.state.write().publication = PublicationState::Open;
            ledger.state.write().dimensions[1].state.pending_publication = 1;
            assert_rejected_unchanged(&mut ledger, output, LedgerCause::PendingPublicationsRemain);
            drop(retained);
        }
    }

    #[test]
    fn one_short_output_limit_leaves_zero_commitments_and_retained_attribution_intact() {
        let mut ledger = ledger(0);
        let account = account();
        let retained = retained_output(&mut ledger, &account);
        ledger.seal_ordinary_work().unwrap();
        assert_rejected_unchanged(
            &mut ledger,
            Some((SCENES, 1)),
            LedgerCause::LimitExceeded {
                class: CounterClass::Committed,
                dimension: SCENES,
                value: 1,
                limit: 0,
            },
        );
        ledger.finish_direct_output(None).unwrap();
        assert_eq!(ledger.dimension_evidence(SCENES).unwrap().committed(), 0);
        assert_eq!(account.snapshot().live_retained_bytes(), 7);
        drop(ledger);
        drop(retained);
    }

    #[test]
    fn discarded_snapshot_backing_does_not_survive_with_shared_scratch_attribution() {
        let mut ledger = ledger(1);
        let scratch = ledger.reserve(BUILD, BYTES, 7).unwrap();
        let strong_probe = Arc::clone(ledger.state.shared().unwrap());
        let (bytes, allocations) = ledger.terminal_snapshot_backing_capacity().unwrap();
        assert!(bytes > 0);
        assert_eq!(allocations, 2);

        ledger.discard_terminal_snapshot_backing();
        assert_eq!(ledger.terminal_snapshot_backing_capacity(), Ok((0, 0)));
        drop(ledger);

        {
            let state = lock(&strong_probe);
            assert_eq!(state.dimension_snapshot_staging.capacity(), 0);
            assert_eq!(state.phase_snapshot_staging.capacity(), 0);
            assert_eq!(state.dimensions.len(), 2);
            assert_eq!(state.phases.len(), 1);
            assert_eq!(state.phase_states.len(), 1);
            assert_eq!(state.current_live_bytes, 7);
            assert_eq!(state.active_reservations, 1);
        }
        drop(scratch);
        let state = lock(&strong_probe);
        assert_eq!(state.current_live_bytes, 0);
        assert_eq!(state.active_reservations, 0);
        assert_eq!(state.dimensions[0].state.current_live_bytes, 0);
        assert_eq!(state.phase_states[0].current_live_bytes, 0);
    }

    #[test]
    fn terminal_completion_cannot_commit_twice_or_resume_work() {
        for output in [None, Some((SCENES, 1))] {
            let mut ledger = ledger(1);
            ledger.finish_direct_output(output).unwrap();
            assert_eq!(
                ledger.finish_direct_output(Some((SCENES, 1))),
                Err(LedgerCause::PublicationAlreadyCompleted)
            );
            assert_eq!(
                ledger.charge_attempted(SCENES, 1),
                Err(LedgerCause::PublicationAlreadyCompleted)
            );
            assert_eq!(
                ledger.dimension_evidence(SCENES).unwrap().committed(),
                u64::from(output.is_some())
            );
        }
    }

    #[test]
    fn output_overflow_and_unknown_dimension_reject_without_partial_retirement() {
        let mut ledger = ledger(u64::MAX);
        let account = account();
        let retained = retained_output(&mut ledger, &account);
        assert_rejected_unchanged(
            &mut ledger,
            Some((3, 1)),
            LedgerCause::UnknownDimension { dimension: 3 },
        );
        for (committed, canonical) in [(u64::MAX, 0), (0, u64::MAX)] {
            {
                let mut state = ledger.state.write();
                state.dimensions[1].state.committed = committed;
                state.dimensions[1].state.committed_canonical_output = canonical;
            }
            assert_rejected_unchanged(
                &mut ledger,
                Some((SCENES, 1)),
                LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Committed,
                    dimension: SCENES,
                },
            );
        }
        drop(retained);
    }

    #[test]
    fn snapshot_measurement_tracks_actual_spare_capacity_and_moves_the_same_backing() {
        let mut ledger = ledger(1);
        {
            let mut state = ledger.state.write();
            let before = capacity_bytes(&state.dimension_snapshot_staging).unwrap()
                + capacity_bytes(&state.phase_snapshot_staging).unwrap();
            state.dimension_snapshot_staging.reserve_exact(5);
            state.phase_snapshot_staging.reserve_exact(3);
            let after = capacity_bytes(&state.dimension_snapshot_staging).unwrap()
                + capacity_bytes(&state.phase_snapshot_staging).unwrap();
            state.current_administrative_bytes += after - before;
            state.peak_administrative_bytes = state
                .peak_administrative_bytes
                .max(state.current_administrative_bytes);
        }
        let (expected_bytes, dimension_pointer, phase_pointer) = {
            let state = ledger.state.read();
            assert!(state.dimension_snapshot_staging.capacity() > state.dimensions.len());
            assert!(state.phase_snapshot_staging.capacity() > state.phases.len());
            (
                u64::try_from(
                    state.dimension_snapshot_staging.capacity()
                        * size_of::<(u8, DimensionSnapshot)>()
                        + state.phase_snapshot_staging.capacity()
                            * size_of::<(u8, PhaseSnapshot)>(),
                )
                .unwrap(),
                &state.dimension_snapshot_staging[0].1 as *const DimensionSnapshot,
                &state.phase_snapshot_staging[0].1 as *const PhaseSnapshot,
            )
        };
        let expected = (expected_bytes, 2);
        let administrative = ledger.known_administrative_bytes(0);
        assert_eq!(ledger.terminal_snapshot_backing_capacity(), Ok(expected));
        assert_eq!(ledger.terminal_snapshot_backing_capacity(), Ok(expected));
        assert_eq!(ledger.known_administrative_bytes(0), administrative);
        ledger.finish_direct_output(Some((SCENES, 1))).unwrap();
        let (snapshot, cause) = ledger.take_terminal_snapshot(0);
        assert_eq!(cause, None);
        assert_eq!(snapshot.owned_backing_capacity(), Ok(expected));
        assert_eq!(
            snapshot.dimension(BYTES).unwrap() as *const _,
            dimension_pointer
        );
        assert_eq!(snapshot.phase(BUILD).unwrap() as *const _, phase_pointer);
        assert_eq!(ledger.terminal_snapshot_backing_capacity(), Ok((0, 0)));
    }

    #[test]
    fn snapshot_backing_counts_only_nonempty_allocations() {
        for dimensions in [false, true] {
            for phases in [false, true] {
                let mut ledger = Ledger::<Owner, u8, u8>::try_new(
                    LedgerLimits::new(
                        0,
                        dimensions.then_some((SCENES, DimensionPolicy::counter(1, 1, 1))),
                    )
                    .unwrap(),
                    if phases { &[BUILD] } else { &[] },
                )
                .unwrap();
                let before = ledger.terminal_snapshot_backing_capacity().unwrap();
                assert_eq!(before.1, u64::from(dimensions) + u64::from(phases));
                assert_eq!(before.0 == 0, !dimensions && !phases);
                ledger.finish_direct_output(None).unwrap();
                let (snapshot, cause) = ledger.take_terminal_snapshot(0);
                assert_eq!(cause, None);
                assert_eq!(snapshot.owned_backing_capacity(), Ok(before));
            }
        }
    }
}
