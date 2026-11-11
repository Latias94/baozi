use super::*;

#[test]
fn finish_error_preserves_real_live_evidence_after_its_reservation_is_released() {
    let mut coordinator = coordinator(20);
    let live = coordinator
        .checkpoint()
        .reserve(Phase::Snapshot, Dimension::AssetBytes, 7)
        .unwrap();
    let error = coordinator
        .finish()
        .expect_err("live bytes prevent clean finalization");
    assert_eq!(
        error.cause(),
        &PublicationCause::Ledger(LedgerCause::LiveReservationsRemain { bytes: 7 })
    );
    assert_eq!(error.snapshot().current_live_bytes(), 7);
    assert_eq!(error.snapshot().peak_live_bytes(), 7);
    assert_eq!(error.snapshot().active_reservations(), 1);
    drop(live);
    assert_eq!(error.snapshot().current_live_bytes(), 7);
    assert_eq!(error.snapshot().active_reservations(), 1);
}

#[test]
fn checkpoint_exposes_control_and_accounting_without_state_authority() {
    let mut coordinator = coordinator(20);
    {
        let mut checkpoint = coordinator.checkpoint();
        poll_core_work(&mut checkpoint).expect("object-safe polling remains active");
        checkpoint
            .report_progress(ObserverPhase::Work, Unit::Work, 1, None)
            .expect("owner-defined progress");
        checkpoint
            .charge_attempted(Dimension::AssetBytes, 2)
            .expect("checked attempted work");
        let mut reservation = checkpoint
            .reserve(Phase::Snapshot, Dimension::AssetBytes, 2)
            .expect("checked storage");
        let split = checkpoint
            .split(&mut reservation, 1)
            .expect("checkpoint may partition live ownership");
        drop(split);
        drop(reservation);
    }

    let snapshot = coordinator.ledger_snapshot();
    assert_eq!(
        snapshot
            .dimension(Dimension::AssetBytes)
            .expect("asset evidence")
            .attempted(),
        2
    );
    assert_eq!(snapshot.current_live_bytes(), 0);
}

#[test]
fn frozen_dimension_and_complete_phase_evidence_obey_the_independent_hard_limit() {
    assert!(matches!(
        LedgerLimits::with_evidence_byte_limit(
            20,
            0,
            [(
                Dimension::AssetBytes,
                DimensionPolicy::reservable_bytes(20, 20, 0, 20),
            )],
        ),
        Err(LedgerLimitsError::Evidence {
            cause: LedgerEvidenceError::LimitExceeded {
                purpose: LedgerEvidencePurpose::Dimensions,
                ..
            },
        })
    ));

    let mut coordinator = coordinator_with_tight_evidence_limit(|| limits(20));
    let reservation = coordinator
        .checkpoint()
        .reserve(Phase::Snapshot, Dimension::AssetBytes, 1)
        .expect("runtime reservation reuses the predeclared phase evidence");
    drop(reservation);
    let snapshot = coordinator
        .finish()
        .expect("predeclared metadata leaves no live reservation");
    assert_eq!(snapshot.current_live_bytes(), 0);
    // The tight public fixture cannot allocate an interim snapshot. Exact capacity
    // coverage is checked on the same owner in the private tight-shared capture test.
    assert!(snapshot.current_administrative_bytes() <= snapshot.peak_administrative_bytes());
    assert!(snapshot.peak_administrative_bytes() > 0);
}

#[test]
fn zero_byte_reservation_capabilities_must_be_released_before_clean_finalization() {
    let mut coordinator = coordinator(20);
    let reservation = coordinator
        .checkpoint()
        .reserve(Phase::Snapshot, Dimension::AssetBytes, 0)
        .expect("zero-byte reservation remains a linear capability");
    let error = coordinator
        .finish()
        .expect_err("an active capability retains ledger state even without payload bytes");
    assert_eq!(
        error.cause(),
        &PublicationCause::Ledger(LedgerCause::ActiveReservationsRemain { count: 1 })
    );
    assert_eq!(error.snapshot().current_live_bytes(), 0);
    assert_eq!(error.snapshot().active_reservations(), 1);
    assert!(error.snapshot().current_administrative_bytes() > 0);
    drop(reservation);
}

#[test]
fn evidence_peak_covers_snapshot_staging_through_final_capture() {
    let mut coordinator = coordinator(20);
    let reservation = coordinator
        .checkpoint()
        .reserve(Phase::Output, Dimension::OutputBytes, 4)
        .unwrap();
    let interim = coordinator.try_ledger_snapshot().unwrap();
    assert_eq!(interim.current_live_bytes(), 4);
    assert!(interim.current_administrative_bytes() > 0);
    assert!(interim.peak_administrative_bytes() > interim.current_administrative_bytes());
    drop(reservation);
    let after_release = coordinator.try_ledger_snapshot().unwrap();
    assert_eq!(after_release.current_live_bytes(), 0);
    assert_eq!(
        after_release.current_administrative_bytes(),
        interim.current_administrative_bytes()
    );
    let snapshot = coordinator.finish().unwrap();
    assert_eq!(
        snapshot.current_administrative_bytes(),
        after_release.current_administrative_bytes()
    );
    assert_eq!(
        snapshot.peak_administrative_bytes(),
        after_release.peak_administrative_bytes()
    );
    assert_eq!(snapshot.peak_live_bytes(), 4);
    assert_eq!(interim.current_live_bytes(), 4);
}

#[test]
fn snapshot_iteration_preserves_sorted_dimensions_and_declared_phase_lifecycle() {
    let limits = LedgerLimits::new(
        20,
        [
            (Dimension::Records, DimensionPolicy::counter(8, 8, 8)),
            (
                Dimension::OutputBytes,
                DimensionPolicy::reservable_bytes(20, 20, 20, 20),
            ),
            (
                Dimension::AssetBytes,
                DimensionPolicy::reservable_bytes(20, 20, 20, 20),
            ),
        ],
    )
    .expect("out-of-order policy is valid");
    let mut coordinator = coordinator_with(OperationControl::default(), limits);
    let output = coordinator
        .checkpoint()
        .reserve(Phase::Output, Dimension::OutputBytes, 1)
        .expect("output phase");
    let snapshot = coordinator
        .checkpoint()
        .reserve(Phase::Snapshot, Dimension::AssetBytes, 1)
        .expect("snapshot phase");
    drop(output);
    drop(snapshot);
    let evidence = coordinator.finish().expect("sorted final evidence");
    assert_eq!(
        evidence
            .dimensions()
            .map(|(dimension, _)| dimension)
            .collect::<Vec<_>>(),
        vec![
            Dimension::AssetBytes,
            Dimension::OutputBytes,
            Dimension::Records,
        ]
    );
    assert_eq!(
        evidence
            .phases()
            .map(|(phase, _)| phase)
            .collect::<Vec<_>>(),
        vec![Phase::Snapshot, Phase::Decode, Phase::Output]
    );
}

fn poll_core_work(poll: &mut dyn OperationPoll) -> Result<(), baozi_operation::ControlCause> {
    poll.poll()
}
