use super::*;

impl<O, D> Ledger<O, D>
where
    O: OperationOwner,
    D: Copy + fmt::Debug,
{
    /// Checks terminal obligations without changing the ledger.
    /// Completion repeats these checks under its own storage guard after final callbacks.
    pub(crate) fn check_direct_output(&self) -> Result<(), LedgerCause<D>> {
        check_direct_output_state(&self.state.read(), &self.work)
    }

    /// Completes the numerical owner after final control and generation reservation.
    ///
    /// Retires only attribution already classified by real retained owners.
    /// The consuming session records its actual output separately and destroys this ledger before
    /// those owners can drop their weak rollback attributions.
    pub(crate) fn finish_direct_output(&mut self) -> Result<(), LedgerCause<D>> {
        let mut state = self.state.write();
        check_direct_output_state(&state, &self.work)?;
        release_retained_output_attributions(&mut state.view_mut());
        state.publication = PublicationState::Published;
        self.work.header.mode = WorkMode::Closed;
        Ok(())
    }
}

fn check_direct_output_state<D: Copy>(
    state: &LedgerState<D>,
    work: &WorkState<D>,
) -> Result<(), LedgerCause<D>> {
    work.check_integrity()?;
    validate_final_snapshot_shape(state, work)?;
    match state.publication {
        PublicationState::Open | PublicationState::Closing => {}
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
        if entry.state.current_live_bytes != entry.state.retained_output_bytes {
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retained::RetainedStorage;

    struct Owner;

    impl OperationOwner for Owner {}

    const BYTES: usize = 0;
    const WORK: usize = 1;

    fn ledger() -> Ledger<Owner, usize> {
        Ledger::try_new(
            LedgerLimits::new(
                4096,
                [
                    (BYTES, DimensionPolicy::reservable_bytes(8, 8, 4096)),
                    (WORK, DimensionPolicy::counter(8, 8)),
                ]
                .into_iter(),
            )
            .unwrap(),
        )
        .unwrap()
    }

    fn usage_ledger() -> Ledger<Owner, usize> {
        Ledger::try_new(
            LedgerLimits::for_resource_usage(
                4096,
                4096,
                [
                    (BYTES, DimensionPolicy::reservable_bytes(8, 8, 4096)),
                    (WORK, DimensionPolicy::counter(8, 8)),
                ]
                .into_iter(),
            )
            .unwrap(),
        )
        .unwrap()
    }

    fn retained_output(ledger: &mut Ledger<Owner, usize>) -> RetainedStorage<Vec<u8>> {
        let mut attribution = ledger.reserve(BYTES, 7).unwrap();
        attribution.retain_for_output().unwrap();
        RetainedStorage::new(vec![42; 7], Some(attribution.take_storage_owner()))
    }

    fn assert_rejected_unchanged(ledger: &mut Ledger<Owner, usize>, cause: LedgerCause<usize>) {
        let full_state = format!("{:?}", *ledger.state.read());
        let dimensions = [BYTES, WORK].map(|key| ledger.dimension_state(key).unwrap());
        let work = [ledger.work.rows[0].state, ledger.work.rows[1].state];
        let header = {
            let state = ledger.state.read();
            (
                state.current_live_bytes,
                state.active_reservations,
                state.retained_output_bytes,
                state.retained_output_reservations,
                state.publication,
                ledger.work.header.mode,
                ledger.work.header.producer_open,
                ledger.work.header.integrity_fault,
            )
        };
        assert_eq!(ledger.check_direct_output(), Err(cause.clone()));
        assert_eq!(format!("{:?}", *ledger.state.read()), full_state);
        assert_eq!(ledger.finish_direct_output(), Err(cause));
        assert_eq!(format!("{:?}", *ledger.state.read()), full_state);
        assert_eq!(
            [BYTES, WORK].map(|key| ledger.dimension_state(key).unwrap()),
            dimensions
        );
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
                ledger.work.header.producer_open,
                ledger.work.header.integrity_fault,
            ),
            header
        );
        assert_eq!(state.dimensions[0].state.retained_output_bytes, 7);
    }

    #[test]
    fn completion_retires_attribution_without_releasing_output_backing() {
        let mut ledger = ledger();
        let output = retained_output(&mut ledger);
        ledger.work.view().charge_attempted([WORK], [2]).unwrap();
        ledger.work.view().complete_observed([WORK], [2]).unwrap();
        ledger.seal_ordinary_work().unwrap();
        let before_check = format!("{:?}", *ledger.state.read());
        assert_eq!(ledger.check_direct_output(), Ok(()));
        assert_eq!(format!("{:?}", *ledger.state.read()), before_check);
        assert_eq!(ledger.work.header.mode, WorkMode::OrdinarySealed);
        ledger.close_work().unwrap();
        let probe = ledger.test_shared_probe();

        ledger.finish_direct_output().unwrap();

        assert_eq!(output.as_ref(), &[42; 7]);
        assert_eq!(probe.current_live_bytes(), 0);
        assert_eq!(probe.active_reservations(), 0);
        let (snapshot, cause) = ledger.take_terminal_snapshot(0).unwrap();
        assert_eq!(cause, None);
        let work = snapshot.dimension(WORK).unwrap();
        assert_eq!(work.attempted(), 2);
        assert_eq!(work.consumed(), 2);
        assert_eq!(snapshot.peak_live_bytes(), 7);
        drop(ledger);
        drop(output);
    }

    #[test]
    fn temporary_live_bytes_and_zero_byte_capabilities_reject_without_mutation() {
        for bytes in [0, 1] {
            let mut ledger = ledger();
            let retained = retained_output(&mut ledger);
            let temporary = ledger.reserve(BYTES, bytes).unwrap();
            let cause = if bytes == 0 {
                LedgerCause::ActiveReservationsRemain { count: 1 }
            } else {
                LedgerCause::LiveReservationsRemain { bytes: 1 }
            };
            assert_rejected_unchanged(&mut ledger, cause);
            drop(temporary);
            drop(retained);
        }
    }

    #[test]
    fn outstanding_work_rejects_even_after_its_remaining_amount_reaches_zero() {
        for complete in [false, true] {
            let mut ledger = ledger();
            let retained = retained_output(&mut ledger);
            let mut frame = ledger.work.view().admit_observed([WORK], [1]).unwrap();
            if complete {
                frame
                    .complete_batch_with_outcome(&mut ledger.work.view(), [1])
                    .into_result()
                    .unwrap();
            }
            assert_rejected_unchanged(
                &mut ledger,
                LedgerCause::OutstandingLinearWorkPermits { count: 1 },
            );
            frame.resolve(&mut ledger.work.view(), false).unwrap();
            drop(retained);
        }
    }

    #[test]
    fn discarded_snapshot_backing_does_not_survive_with_shared_scratch_attribution() {
        let mut ledger = ledger();
        let scratch = ledger.reserve(BYTES, 7).unwrap();
        let strong_probe = Arc::clone(ledger.state.shared().unwrap());
        let bytes = ledger
            .terminal_snapshot_backing_capacity()
            .unwrap()
            .unwrap();
        assert!(bytes > 0);

        ledger.discard_terminal_snapshot_backing();
        assert_eq!(ledger.terminal_snapshot_backing_capacity(), Ok(None));
        drop(ledger);

        {
            let state = lock(&strong_probe);
            assert_eq!(state.dimension_snapshot_staging, None);
            assert_eq!(state.dimensions.len(), 2);
            assert_eq!(state.current_live_bytes, 7);
            assert_eq!(state.active_reservations, 1);
        }
        drop(scratch);
        let state = lock(&strong_probe);
        assert_eq!(state.current_live_bytes, 0);
        assert_eq!(state.active_reservations, 0);
        assert_eq!(state.dimensions[0].state.current_live_bytes, 0);
    }

    #[test]
    fn terminal_completion_cannot_finish_twice_or_resume_work() {
        let mut ledger = ledger();
        ledger.finish_direct_output().unwrap();
        assert_eq!(
            ledger.finish_direct_output(),
            Err(LedgerCause::PublicationAlreadyCompleted)
        );
        assert_eq!(
            ledger.work.view().charge_attempted([WORK], [1]),
            Err(LedgerCause::PublicationAlreadyCompleted)
        );
    }

    #[test]
    fn snapshot_measurement_tracks_actual_spare_capacity_and_moves_the_same_backing() {
        let mut ledger = ledger();
        {
            let mut state = ledger.state.write();
            let staging = state.dimension_snapshot_staging.as_mut().unwrap();
            let before = capacity_bytes(staging).unwrap();
            staging.reserve_exact(5);
            let after = capacity_bytes(staging).unwrap();
            state.current_administrative_bytes += after - before;
        }
        let (expected_bytes, pointer) = {
            let state = ledger.state.read();
            let staging = state.dimension_snapshot_staging.as_ref().unwrap();
            assert!(staging.capacity() > state.dimensions.len());
            (capacity_bytes(staging).unwrap(), staging.as_ptr())
        };
        let expected = expected_bytes;
        let administrative = ledger.known_administrative_bytes(0);
        assert_eq!(
            ledger.terminal_snapshot_backing_capacity(),
            Ok(Some(expected))
        );
        assert_eq!(ledger.known_administrative_bytes(0), administrative);
        ledger.finish_direct_output().unwrap();
        let (snapshot, cause) = ledger.take_terminal_snapshot(0).unwrap();
        assert_eq!(cause, None);
        assert_eq!(snapshot.owned_backing_capacity(), Ok(expected));
        assert_eq!(snapshot.dimension(BYTES).unwrap() as *const _, pointer);
        assert_eq!(ledger.terminal_snapshot_backing_capacity(), Ok(None));
    }

    #[test]
    fn snapshot_backing_measures_empty_and_nonempty_rows() {
        for dimensions in [false, true] {
            let mut ledger = Ledger::<Owner, usize>::try_new(
                LedgerLimits::new(
                    0,
                    dimensions
                        .then_some((WORK, DimensionPolicy::counter(1, 1)))
                        .into_iter(),
                )
                .unwrap(),
            )
            .unwrap();
            let before = ledger
                .terminal_snapshot_backing_capacity()
                .unwrap()
                .unwrap();
            assert_eq!(before == 0, !dimensions);
            ledger.finish_direct_output().unwrap();
            let (snapshot, cause) = ledger.take_terminal_snapshot(0).unwrap();
            assert_eq!(cause, None);
            assert_eq!(snapshot.owned_backing_capacity(), Ok(before));

            let mut usage = Ledger::<Owner, usize>::try_new(
                LedgerLimits::for_resource_usage(
                    0,
                    4096,
                    dimensions
                        .then_some((WORK, DimensionPolicy::counter(1, 1)))
                        .into_iter(),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(usage.terminal_snapshot_backing_capacity(), Ok(None));
            assert_eq!(
                usage.take_terminal_snapshot(0),
                Err(LedgerCause::FinalSnapshotShapeMismatch)
            );
        }
    }

    #[test]
    fn resource_usage_capture_checks_actual_administrative_coverage_without_snapshot_backing() {
        assert!(matches!(
            LedgerLimits::for_resource_usage(
                4096,
                0,
                [(WORK, DimensionPolicy::counter(8, 8))].into_iter(),
            ),
            Err(LedgerLimitsError::Evidence {
                cause: LedgerEvidenceError::LimitExceeded {
                    purpose: LedgerEvidencePurpose::Dimensions,
                    limit: 0,
                    ..
                }
            })
        ));
        for overcounted in [false, true] {
            let mut ledger = usage_ledger();
            let reservation = ledger.reserve(BYTES, 0).unwrap();
            drop(reservation);
            let actual = ledger.known_administrative_bytes(0).unwrap();
            ledger.state.write().current_administrative_bytes =
                if overcounted { actual + 1 } else { actual - 1 };
            let (_, cause) = ledger.take_terminal_resource_usage(0, WORK, BYTES).unwrap();
            assert_eq!(cause, Some(LedgerCause::FinalSnapshotShapeMismatch));
            assert_eq!(ledger.known_administrative_bytes(0), Some(actual));
            assert_eq!(ledger.terminal_snapshot_backing_capacity(), Ok(None));
        }
    }

    #[test]
    fn resource_usage_completion_rejects_incomplete_real_rows_without_snapshot_backing() {
        for missing_work in [false, true] {
            let mut ledger = usage_ledger();
            if missing_work {
                ledger.work.rows.pop();
            } else {
                ledger.state.write().dimensions.pop();
            }
            let before = format!("{:?}", *ledger.state.read());
            assert_eq!(
                ledger.check_direct_output(),
                Err(LedgerCause::FinalSnapshotShapeMismatch)
            );
            assert_eq!(
                ledger.finish_direct_output(),
                Err(LedgerCause::FinalSnapshotShapeMismatch)
            );
            let (_, cause) = ledger
                .take_terminal_resource_usage(0, BYTES, BYTES)
                .unwrap();
            assert_eq!(cause, Some(LedgerCause::FinalSnapshotShapeMismatch));
            assert_eq!(format!("{:?}", *ledger.state.read()), before);
        }
    }
}
