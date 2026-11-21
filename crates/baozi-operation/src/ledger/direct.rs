use super::*;

impl<O, D> Ledger<O, D>
where
    O: OperationOwner,
    D: Copy + fmt::Debug,
{
    /// Seals ordinary admission and checks for remaining temporary reservations before callbacks.
    pub(crate) fn seal_direct_output(&mut self) -> Result<(), LedgerCause<D>> {
        let mut state = self.state.write();
        if self.work.header.mode == WorkMode::Ordinary {
            if state.publication == PublicationState::Open {
                state.publication = PublicationState::Closing;
            }
            self.work.header.mode = WorkMode::OrdinarySealed;
        }
        check_direct_output_state(&state.header)
    }

    /// Completes the numerical owner and reads its resource observations under the same guard.
    ///
    /// Retires only attribution already classified by real retained owners.
    /// The storage state may outlive the invocation through an in-flight Weak upgrade.
    /// Published makes a delayed classified release inert under the same storage lock.
    pub(crate) fn finish_direct_output(
        &mut self,
        progress_bytes: Option<u64>,
        work_dimension: usize,
        scratch_dimension: usize,
    ) -> Result<StoreResourceUsage, LedgerCause<D>> {
        let shared_storage = self.state.shared().is_some();
        let mut state = self.state.write();
        check_direct_output_state(&state.header)?;
        let administration = progress_bytes.and_then(|bytes| {
            Self::administrative_bytes(&self.work, &state, bytes, shared_storage)
        });
        if administration != Some(state.current_administrative_bytes) {
            return Err(LedgerCause::StateShapeMismatch);
        }
        let resources =
            usage::resource_usage(&state, &self.work, work_dimension, scratch_dimension)?;
        // Every remaining live charge belongs to an output owner. Retire the charges while
        // leaving the actual output storage in those owners.
        for entry in &mut state.rows {
            entry.state.current_live_bytes = 0;
        }
        state.current_live_bytes = 0;
        state.active_reservations = 0;
        state.retained_output_bytes = 0;
        state.retained_output_reservations = 0;
        state.publication = PublicationState::Published;
        self.work.header.mode = WorkMode::Closed;
        Ok(resources)
    }
}

fn check_direct_output_state<D>(header: &LedgerHeader) -> Result<(), LedgerCause<D>> {
    match header.publication {
        PublicationState::Open | PublicationState::Closing => {}
        PublicationState::Published => return Err(LedgerCause::PublicationAlreadyCompleted),
    }
    let temporary_bytes = header
        .current_live_bytes
        .checked_sub(header.retained_output_bytes)
        .ok_or(LedgerCause::StateShapeMismatch)?;
    if temporary_bytes != 0 {
        return Err(LedgerCause::LiveReservationsRemain {
            bytes: temporary_bytes,
        });
    }
    let temporary_reservations = header
        .active_reservations
        .checked_sub(header.retained_output_reservations)
        .ok_or(LedgerCause::StateShapeMismatch)?;
    if temporary_reservations != 0 {
        return Err(LedgerCause::ActiveReservationsRemain {
            count: temporary_reservations,
        });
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
                &[
                    (BYTES, DimensionPolicy::reservable_bytes(8, 8, 4096)),
                    (WORK, DimensionPolicy::counter(8, 8)),
                ],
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
        assert_eq!(ledger.seal_direct_output(), Err(cause.clone()));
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
            )
        };
        assert_eq!(
            ledger.finish_direct_output(Some(0), WORK, BYTES),
            Err(cause)
        );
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
            ),
            header
        );
        assert_eq!(state.retained_output_bytes, 7);
        assert_eq!(state.retained_output_reservations, 1);
    }

    #[test]
    fn completion_retires_attribution_without_releasing_output_backing() {
        let mut ledger = ledger();
        let output = retained_output(&mut ledger);
        ledger.work.view().charge_attempted([WORK], [2]).unwrap();
        ledger.work.view().complete_observed([WORK], [2]).unwrap();
        ledger.seal_direct_output().unwrap();
        assert_eq!(ledger.work.header.mode, WorkMode::OrdinarySealed);
        ledger.close_work();
        let probe = ledger.test_shared_probe();

        let usage = ledger.finish_direct_output(Some(0), WORK, BYTES).unwrap();

        assert_eq!(output.as_ref(), &[42; 7]);
        assert_eq!(probe.current_live_bytes(), 0);
        assert_eq!(probe.active_reservations(), 0);
        assert_eq!(usage.attempted_work(), 2);
        assert_eq!(usage.consumed_work(), 2);
        assert_eq!(usage.peak_live_bytes(), 7);
        assert_eq!(usage.peak_staging_bytes(), 7);
        drop(ledger);
        drop(output);
    }

    #[test]
    fn temporary_live_bytes_and_zero_byte_capabilities_reject_without_mutation() {
        let mut ledger = Ledger::try_new(
            LedgerLimits::new(
                4096,
                &[
                    (BYTES, DimensionPolicy::reservable_bytes(8, 8, 4096)),
                    (WORK, DimensionPolicy::reservable_bytes(8, 8, 4096)),
                ],
            )
            .unwrap(),
        )
        .unwrap();
        let retained = retained_output(&mut ledger);
        let temporary = ledger.reserve(WORK, 1).unwrap();
        let zero = ledger.reserve(BYTES, 0).unwrap();

        assert_rejected_unchanged(
            &mut ledger,
            LedgerCause::LiveReservationsRemain { bytes: 1 },
        );
        drop(temporary);
        assert_rejected_unchanged(
            &mut ledger,
            LedgerCause::ActiveReservationsRemain { count: 1 },
        );
        drop(zero);

        ledger.seal_direct_output().unwrap();
        let usage = ledger.finish_direct_output(Some(0), WORK, BYTES).unwrap();
        assert_eq!(usage.peak_live_bytes(), 8);
        assert_eq!(usage.peak_staging_bytes(), 7);
        assert_eq!(retained.as_ref(), &[42; 7]);
    }

    #[test]
    fn shared_scratch_releases_its_original_rows_after_ledger_drop() {
        let mut ledger = ledger();
        let scratch = ledger.reserve(BYTES, 7).unwrap();
        let strong_probe = Arc::clone(ledger.state.shared().unwrap());
        drop(ledger);

        {
            let state = lock(&strong_probe);
            assert_eq!(state.rows.len(), 1);
            assert_eq!(state.current_live_bytes, 7);
            assert_eq!(state.active_reservations, 1);
        }
        drop(scratch);
        let state = lock(&strong_probe);
        assert_eq!(state.current_live_bytes, 0);
        assert_eq!(state.active_reservations, 0);
        assert_eq!(state.rows[0].state.current_live_bytes, 0);
    }

    #[test]
    fn terminal_completion_cannot_finish_twice_or_resume_work() {
        let mut ledger = ledger();
        ledger.finish_direct_output(Some(0), WORK, BYTES).unwrap();
        assert_eq!(
            ledger.finish_direct_output(Some(0), WORK, BYTES),
            Err(LedgerCause::PublicationAlreadyCompleted)
        );
        assert_eq!(
            ledger.work.view().charge_attempted([WORK], [1]),
            Err(LedgerCause::PublicationAlreadyCompleted)
        );
    }

    #[test]
    fn resource_usage_capture_checks_actual_administrative_coverage() {
        assert!(matches!(
            LedgerLimits::with_evidence_byte_limit(
                4096,
                0,
                &[(WORK, DimensionPolicy::counter(8, 8))],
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
            let mut ledger = ledger();
            let output = retained_output(&mut ledger);
            let actual = ledger.known_administrative_bytes(0).unwrap();
            ledger.state.write().current_administrative_bytes =
                if overcounted { actual + 1 } else { actual - 1 };
            assert_eq!(
                ledger.finish_direct_output(Some(0), WORK, BYTES),
                Err(LedgerCause::StateShapeMismatch)
            );
            assert_eq!(ledger.known_administrative_bytes(0), Some(actual));
            let state = ledger.state.read();
            assert_eq!(state.publication, PublicationState::Open);
            assert_eq!(state.current_live_bytes, 7);
            assert_eq!(state.active_reservations, 1);
            drop(state);
            ledger.state.write().current_administrative_bytes = actual;
            let usage = ledger.finish_direct_output(Some(0), WORK, BYTES).unwrap();
            assert_eq!(usage.peak_live_bytes(), 7);
            assert_eq!(output.as_ref(), &[42; 7]);
            drop(ledger);
            drop(output);
        }
    }
}
