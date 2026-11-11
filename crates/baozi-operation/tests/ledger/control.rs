use super::*;

#[test]
fn progress_observers_can_release_same_ledger_reservations_without_blocking() {
    let reservation_slot = Arc::new(Mutex::new(None::<Reservation>));
    let reservation_from_observer = Arc::clone(&reservation_slot);
    let observer = move |_| {
        let reservation = reservation_from_observer
            .lock()
            .expect("observer reservation lock")
            .take()
            .expect("observer reservation");
        drop(reservation);
        ProgressDecision::Continue
    };
    let mut coordinator = coordinator_with(
        OperationControl::default().with_progress_observer(observer),
        limits(20),
    );
    let reservation = coordinator
        .checkpoint()
        .reserve(Phase::Snapshot, Dimension::AssetBytes, 4)
        .expect("observer reservation");
    *reservation_slot.lock().expect("reservation slot") = Some(reservation);

    let current_live_bytes = run_with_timeout(move || {
        coordinator
            .report_progress(ObserverPhase::Work, Unit::Work, 1, Some(1))
            .expect("observer progress");
        coordinator.ledger_snapshot().current_live_bytes()
    });
    assert_eq!(current_live_bytes, 0);
}

#[test]
fn cancellation_callback_can_release_same_ledger_reservation_without_blocking() {
    let reservation_slot = Arc::new(Mutex::new(None::<Reservation>));
    let control = OperationControl::default().with_cancellation(ReleasingCancellation {
        reservation: Arc::clone(&reservation_slot),
    });
    let mut coordinator = coordinator_with(control, limits(20));
    let reservation = coordinator
        .checkpoint()
        .reserve(Phase::Snapshot, Dimension::AssetBytes, 4)
        .expect("cancellation reservation");
    *reservation_slot.lock().expect("reservation slot") = Some(reservation);

    let current_live_bytes = run_with_timeout(move || {
        coordinator.poll().expect("cancellation poll");
        coordinator.ledger_snapshot().current_live_bytes()
    });
    assert_eq!(current_live_bytes, 0);
}

#[test]
fn final_observer_can_release_the_same_direct_ledger_storage_without_blocking() {
    let slot = Arc::new(Mutex::new(None::<RetainedStorage<Vec<u8>>>));
    let from_observer = Arc::clone(&slot);
    let control = OperationControl::default().with_progress_observer(move |_| {
        drop(
            from_observer
                .lock()
                .unwrap()
                .take()
                .expect("actual retained payload"),
        );
        ProgressDecision::Continue
    });
    let mut operation = direct_operation(control);
    let payload = direct_storage(&mut operation, 7);
    let admitted_bytes = CapacityPlan::for_type::<u8>(0, 0, payload.as_ref().len())
        .unwrap()
        .envelope_delta_bytes()
        .unwrap();
    assert_eq!(payload.as_ref(), &[42; 7]);
    *slot.lock().unwrap() = Some(payload);
    let work_before_finish = operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            actions.work_counters(Dimension::Records)
        })
        .unwrap();
    let snapshot = run_with_timeout(move || {
        operation
            .finish_without_output(
                None,
                FinalProgress::new(ObserverPhase::Publish, Unit::Work, 7),
            )
            .unwrap()
            .snapshot
    });
    assert!(slot.lock().unwrap().is_none());
    assert_eq!(snapshot.as_ref().current_live_bytes(), 0);
    assert_eq!(snapshot.as_ref().active_reservations(), 0);
    assert_eq!(
        snapshot
            .as_ref()
            .dimension(Dimension::OutputBytes)
            .unwrap()
            .peak_live_bytes(),
        admitted_bytes,
    );
    let records = snapshot.as_ref().dimension(Dimension::Records).unwrap();
    assert_eq!(
        (records.attempted(), records.consumed()),
        (work_before_finish.0, work_before_finish.1),
    );
    assert_eq!(work_before_finish.2, 0);
}

#[test]
fn final_observer_cancel_and_panic_reject_direct_completion() {
    assert_final_control_failure(
        |_| ProgressDecision::Cancel,
        ControlCause::Cancelled {
            origin: CancellationOrigin::Observer,
        },
    );
    assert_final_control_failure(
        |_| panic!("final observer panic"),
        ControlCause::ObserverPanicked,
    );
}

fn assert_final_control_failure(
    observer: impl ProgressObserver<ObserverPhase, Unit>,
    expected: ControlCause,
) {
    let mut operation =
        direct_operation(OperationControl::default().with_progress_observer(observer));
    let payload = direct_storage(&mut operation, 5);
    let admitted_bytes = CapacityPlan::for_type::<u8>(0, 0, payload.as_ref().len())
        .unwrap()
        .envelope_delta_bytes()
        .unwrap();
    assert_eq!(payload.as_ref(), &[42; 5]);
    let work_before_finish = operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            actions.work_counters(Dimension::Records)
        })
        .unwrap();
    drop(payload);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 5),
        )
        .unwrap();
    assert_eq!(finished.control_cause, Some(expected));
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(_)
    ));
    assert!(finished.output.is_none());
    let snapshot = finished.snapshot.as_ref();
    assert_eq!(snapshot.current_live_bytes(), 0);
    assert_eq!(snapshot.active_reservations(), 0);
    assert_eq!(
        snapshot
            .dimension(Dimension::OutputBytes)
            .unwrap()
            .peak_live_bytes(),
        admitted_bytes,
    );
    let records = snapshot.dimension(Dimension::Records).unwrap();
    assert_eq!(
        (records.attempted(), records.consumed()),
        (work_before_finish.0, work_before_finish.1),
    );
    assert_eq!(work_before_finish.2, 0);
    assert_eq!(records.pending_publication(), 0);
    assert_eq!(records.committed(), 0);
}

#[test]
fn final_observer_decision_bypasses_exhausted_transient_delivery_limits() {
    let cases = [
        (
            "zero event quota",
            ProgressDeliveryLimits::new(0, usize::MAX, 1),
            Some(ObserverPhase::Publish),
            vec![ObserverPhase::Publish],
        ),
        (
            "exhausted event quota",
            ProgressDeliveryLimits::new(1, usize::MAX, 1),
            Some(ObserverPhase::Work),
            vec![ObserverPhase::Work, ObserverPhase::Publish],
        ),
        (
            "zero byte quota",
            ProgressDeliveryLimits::new(usize::MAX, 0, 1),
            None,
            vec![ObserverPhase::Publish],
        ),
    ];
    for (case, limits, prior, expected) in cases {
        let events = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&events);
        let control = OperationControl::default()
            .with_progress_limits(limits)
            .with_progress_observer(move |event: ProgressEvent<ObserverPhase, Unit>| {
                observed.lock().unwrap().push(event.phase());
                if event.phase() == ObserverPhase::Publish {
                    ProgressDecision::Cancel
                } else {
                    ProgressDecision::Continue
                }
            });
        let mut operation = direct_operation(control);
        if let Some(phase) = prior {
            direct_progress(&mut operation, phase, 1, 3);
        }
        let finished = operation
            .finish_without_output(
                None,
                FinalProgress::new(ObserverPhase::Publish, Unit::Work, 3),
            )
            .unwrap();
        assert_eq!(
            finished.control_cause,
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Observer
            }),
            "{case}"
        );
        assert_eq!(*events.lock().unwrap(), expected, "{case}");
        assert!(finished.output.is_none());
        assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
        assert_eq!(
            finished
                .snapshot
                .as_ref()
                .dimension(Dimension::Records)
                .unwrap()
                .committed(),
            0
        );
    }
}

#[test]
fn final_progress_is_delivered_after_an_identical_transient_report() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&events);
    let control = OperationControl::default().with_progress_observer(
        move |event: ProgressEvent<ObserverPhase, Unit>| {
            let mut events = observed.lock().unwrap();
            events.push((event.phase(), event.completed(), event.total()));
            if events.len() == 2 {
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        },
    );
    let mut operation = direct_operation(control);
    direct_progress(&mut operation, ObserverPhase::Publish, 3, 3);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 3),
        )
        .unwrap();
    assert_eq!(
        finished.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Observer
        })
    );
    assert_eq!(
        *events.lock().unwrap(),
        [(ObserverPhase::Publish, 3, Some(3)); 2]
    );
    assert!(finished.output.is_none());
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
}

#[test]
fn final_callback_can_run_nested_work_and_the_last_poll_observes_its_cancellation() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let token = CancellationToken::new();
    let from_observer = token.clone();
    let nested_runs = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&nested_runs);
    let control = OperationControl::default()
        .with_cancellation(token)
        .with_progress_observer(move |_| {
            coordinator(0).poll().unwrap();
            observed.fetch_add(1, Ordering::SeqCst);
            from_observer.cancel();
            ProgressDecision::Continue
        });
    let operation = direct_operation(control);
    let finished = run_with_timeout(move || {
        operation
            .finish_without_output(
                None,
                FinalProgress::new(ObserverPhase::Publish, Unit::Work, 4),
            )
            .unwrap()
    });
    assert_eq!(
        finished.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    );
    assert_eq!(nested_runs.load(Ordering::SeqCst), 1);
    assert!(finished.output.is_none());
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
}

#[test]
fn invalid_final_progress_still_rejects_the_consuming_direct_owner() {
    let mut operation = direct_operation(OperationControl::default());
    direct_progress(&mut operation, ObserverPhase::Publish, 5, 5);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 4),
        )
        .unwrap();
    assert!(matches!(
        finished.control_cause,
        Some(ControlCause::InvalidProgress { .. })
    ));
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(_)
    ));
    assert!(finished.output.is_none());
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
}
