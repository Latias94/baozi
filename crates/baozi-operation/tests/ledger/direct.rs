use super::*;

#[test]
fn no_output_completion_preserves_the_literal_work_prefix_without_commitments() {
    let mut operation = direct_operation(OperationControl::default());
    let initial = operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            actions.work_counters(Dimension::Records)
        })
        .unwrap();
    assert!(initial.0 >= 2);
    operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            for _ in 0..2 {
                actions.begin_action(1)?;
                actions.complete_action()?;
            }
            Ok(())
        })
        .unwrap();
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 2),
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    let work = finished
        .snapshot
        .as_ref()
        .dimension(Dimension::Records)
        .unwrap();
    assert_eq!(
        (work.attempted(), work.consumed()),
        (initial.0 + 2, initial.1 + 2)
    );
    assert_eq!(work.pending_publication(), 0);
    assert_eq!(work.committed(), 0);
    assert_eq!(work.published_outcome_evidence(), 0);
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
    assert_eq!(finished.snapshot.as_ref().active_reservations(), 0);
}

#[test]
fn real_payload_and_snapshot_keep_the_account_until_their_last_owner_in_either_drop_order() {
    for snapshot_first in [false, true] {
        let (mut operation, factory) = direct_owner(OperationControl::default());
        let payload = direct_storage(&mut operation, 7);
        let retained = operation.account().snapshot();
        assert!(retained.live_retained_bytes() >= 7);
        let finished = operation
            .finish_without_output(
                None,
                FinalProgress::new(ObserverPhase::Publish, Unit::Work, 7),
            )
            .unwrap();
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        assert!(finished.output.is_none());
        assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
        assert_eq!(finished.snapshot.as_ref().active_reservations(), 0);
        assert!(finished.snapshot.as_ref().peak_live_bytes() >= retained.live_retained_bytes());
        assert_eq!(factory.snapshot().live_accounts(), 1);
        if snapshot_first {
            drop(finished);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            assert_eq!(payload.as_ref(), &[42; 7]);
            drop(payload);
        } else {
            drop(payload);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
            drop(finished);
        }
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn real_payload_survives_operation_drop_and_cross_thread_transfer() {
    let (mut operation, factory) = direct_owner(OperationControl::default());
    let payload = direct_storage(&mut operation, 7);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 7),
        )
        .unwrap();
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    std::thread::spawn(move || {
        assert_eq!(payload.as_ref(), &[42; 7]);
        drop(payload);
    })
    .join()
    .unwrap();
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn real_payload_and_snapshot_release_their_account_during_unwind() {
    let (mut operation, factory) = direct_owner(OperationControl::default());
    let payload = direct_storage(&mut operation, 7);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 7),
        )
        .unwrap();
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _owners = (payload, finished);
        panic!("exercise real retained owner cleanup");
    }));
    assert!(unwind.is_err());
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn denied_capacity_keeps_the_real_account_and_terminal_snapshot_truthful() {
    let mut operation = direct_operation(OperationControl::default());
    let before = operation.account().snapshot();
    let result = operation.with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
        actions.reserve_retained(Phase::Output, Dimension::OutputBytes, 129, 1)
    });
    assert!(matches!(
        result,
        Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            class: CounterClass::Live,
            dimension: Dimension::OutputBytes,
            value: 129,
            limit: 128,
        }))
    ));
    assert_eq!(operation.account().snapshot(), before);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 0),
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(_)
    ));
    let output = finished
        .snapshot
        .as_ref()
        .dimension(Dimension::OutputBytes)
        .unwrap();
    assert_eq!(output.current_live_bytes(), 0);
    assert_eq!(output.peak_live_bytes(), 0);
    assert_eq!(output.committed(), 0);
}
