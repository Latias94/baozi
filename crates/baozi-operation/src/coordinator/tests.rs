use super::*;
use crate::ledger::{test_evidence_allocation_guard, test_fail_next_evidence_allocation};
use crate::{DimensionPolicy, ledger::WorkLane};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug)]
struct Owner;

impl OperationOwner for Owner {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Final,
}

impl ProgressPhase for Phase {
    fn order(self) -> u32 {
        0
    }

    fn stable_id(self) -> &'static str {
        "final"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Unit {
    Work,
}

impl ProgressUnit for Unit {
    fn stable_id(self) -> &'static str {
        "work"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Dimension {
    Ordinary,
}

#[test]
fn final_control_requires_resolved_work_and_never_replays_delivery() {
    let events = Arc::new(AtomicUsize::new(0));
    let event_calls = Arc::clone(&events);
    let control =
        OperationControl::default().with_progress_observer(move |_: ProgressEvent<Phase, Unit>| {
            event_calls.fetch_add(1, Ordering::SeqCst);
            ProgressDecision::Continue
        });
    let mut coordinator = OperationCoordinator::<Owner, Phase, Phase, Unit, Dimension>::try_new(
        control,
        LedgerLimits::new(
            0,
            [(Dimension::Ordinary, DimensionPolicy::counter(32, 32, 0))],
        )
        .unwrap(),
        &[Phase::Final],
    )
    .unwrap();
    let (layout, mut producer) = {
        let (mut internal, _) = coordinator.retained_ledger_mut().split_internal();
        let layout = internal.bind_ordinary([Dimension::Ordinary]).unwrap();
        let producer = layout
            .admit_observed(
                &mut internal.reborrow().unwrap().work,
                [4],
                WorkLane::Producer,
            )
            .unwrap();
        let share = internal
            .bind_share([Dimension::Ordinary, Dimension::Ordinary])
            .unwrap();
        let mut frame = share
            .admit_observed(
                &mut internal.reborrow().unwrap().work,
                [1, 1],
                WorkLane::Internal,
            )
            .unwrap();
        frame
            .complete_batch_with_outcome(&share, &mut internal.reborrow().unwrap().work, [1, 1])
            .into_result()
            .unwrap();
        internal.resolve(share, &mut frame, false).unwrap();
        (layout, producer)
    };
    {
        let (mut internal, _) = coordinator.retained_ledger_mut().split_internal();
        producer
            .complete_batch_with_outcome(&layout, &mut internal.reborrow().unwrap().work, [4])
            .into_result()
            .unwrap();
    }
    assert_eq!(
        coordinator.retained_ledger_mut().seal_ordinary_work(),
        Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
    );
    assert_eq!(events.load(Ordering::SeqCst), 0);
    coordinator
        .retained_ledger_mut()
        .split_internal()
        .0
        .resolve(layout, &mut producer, false)
        .unwrap();
    for total in [1, 2] {
        coordinator
            .view()
            .try_prepare_terminal_control(FinalProgress::new(Phase::Final, Unit::Work, total))
            .unwrap();
    }
    assert_eq!(events.load(Ordering::SeqCst), 1);
    assert_eq!(
        coordinator.reported_progress(Phase::Final, Unit::Work),
        None
    );
    assert_eq!(
        coordinator
            .retained_ledger_mut()
            .charge_attempted(Dimension::Ordinary, 1),
        Err(LedgerCause::PublicationAlreadyPending)
    );
    coordinator
        .retained_ledger_mut()
        .finish_direct_output()
        .unwrap();
    assert!(matches!(
        coordinator
            .retained_ledger_mut()
            .split_internal()
            .0
            .bind_share([Dimension::Ordinary]),
        Err(LedgerCause::PublicationAlreadyCompleted)
    ));
    let expected_administration = coordinator.known_administrative_bytes().unwrap();
    let snapshot = coordinator.finish().unwrap();
    let work = snapshot.dimension(Dimension::Ordinary).unwrap();
    assert_eq!((work.attempted(), work.consumed()), (6, 6));
    assert_eq!(
        snapshot.current_administrative_bytes(),
        expected_administration
    );
    assert!(snapshot.has_exact_administrative_coverage());
    assert_eq!(events.load(Ordering::SeqCst), 1);
}

#[test]
fn exclusive_progress_retains_capacity_and_releases_it_after_the_actual_action_closes() {
    let limits = LedgerLimits::new(
        0,
        [(Dimension::Ordinary, DimensionPolicy::counter(2, 2, 0))],
    )
    .unwrap();
    let mut coordinator = OperationCoordinator::<Owner, Phase, Phase, Unit, Dimension>::try_new(
        OperationControl::default(),
        limits,
        &[Phase::Final],
    )
    .unwrap();
    let mut physical = [0_u8; 2];
    {
        let (mut poll, mut progress, ledger) = coordinator.split_exclusive_progress_and_ledger();
        let (mut work, mut storage) = ledger.view().into_exclusive().unwrap();
        let layout = work.bind([Dimension::Ordinary]).unwrap();
        let mut frame = layout
            .admit_observed(&mut work.work, [2], crate::ledger::WorkLane::Producer)
            .unwrap();
        physical[0] = 17;
        frame
            .complete_batch_with_outcome(&layout, &mut work.work, [1])
            .into_result()
            .unwrap();
        progress
            .report_progress(
                &mut poll,
                &mut storage,
                Phase::Final,
                Unit::Work,
                1,
                Some(2),
            )
            .unwrap();
        assert_eq!(work.counters(Dimension::Ordinary).unwrap(), (2, 1, 1));
        assert_eq!(frame.remaining, [1]);
        assert_eq!(progress.progress.len(), 1);
        let ProgressRows {
            rows,
            retained_bytes,
        } = &progress.progress;
        assert_eq!(
            **retained_bytes,
            u64::try_from(rows.capacity() * std::mem::size_of::<((Phase, Unit), ProgressState)>())
                .unwrap()
        );
        assert!(**retained_bytes > 0);
        physical[1] = 29;
        frame
            .complete_batch_with_outcome(&layout, &mut work.work, [1])
            .into_result()
            .unwrap();
        frame.resolve(&layout, &mut work.work, false).unwrap();
        work.check_quiescent().unwrap();
    }
    assert_eq!(physical, [17, 29]);
    assert_eq!(
        coordinator.reported_progress(Phase::Final, Unit::Work),
        Some((1, Some(2)))
    );
    let retained = coordinator.progress_evidence_bytes;
    let expected_administration = coordinator.known_administrative_bytes().unwrap();
    let snapshot = coordinator.finish().unwrap();
    assert_eq!(
        snapshot.current_administrative_bytes(),
        expected_administration
    );
    assert!(snapshot.peak_administrative_bytes() >= retained);
    let work = snapshot.dimension(Dimension::Ordinary).unwrap();
    assert_eq!((work.attempted(), work.consumed()), (2, 2));
}

#[test]
fn exclusive_progress_capacity_denial_uses_the_same_budget_and_terminal_owner() {
    let limits = LedgerLimits::new(0, [])
        .unwrap()
        .try_with_evidence_byte_limit(0)
        .unwrap();
    let mut coordinator = OperationCoordinator::<Owner, Phase, Phase, Unit, Dimension>::try_new(
        OperationControl::default(),
        limits,
        &[],
    )
    .unwrap();
    let cause = {
        let (mut poll, mut progress, ledger) = coordinator.split_exclusive_progress_and_ledger();
        let (work, mut storage) = ledger.view().into_exclusive().unwrap();
        let cause = progress
            .report_progress(&mut poll, &mut storage, Phase::Final, Unit::Work, 1, None)
            .unwrap_err();
        assert!(matches!(
            &cause,
            ControlCause::ProgressStorage {
                cause: ProgressStorageError::Evidence {
                    cause: LedgerEvidenceError::LimitExceeded {
                        purpose: crate::LedgerEvidencePurpose::Progress,
                        limit: 0,
                        ..
                    }
                }
            }
        ));
        assert_eq!(progress.progress.len(), 0);
        let ProgressRows {
            rows,
            retained_bytes,
        } = &progress.progress;
        assert!(rows.is_empty());
        assert_eq!(rows.capacity(), 0);
        assert_eq!(**retained_bytes, 0);
        assert_eq!(poll.poll(), Err(cause.clone()));
        work.check_quiescent().unwrap();
        cause
    };
    let expected_administration = coordinator.known_administrative_bytes().unwrap();
    let (terminal, snapshot) = coordinator.finish().unwrap_err().into_parts();
    assert_eq!(terminal, crate::PublicationCause::Control(cause));
    assert_eq!(
        snapshot.current_administrative_bytes(),
        expected_administration
    );
}

#[test]
fn terminal_capture_rejects_progress_credit_that_disagrees_with_its_actual_buffer() {
    for overcounted in [false, true] {
        let limits = LedgerLimits::new(0, []).unwrap();
        let mut coordinator =
            OperationCoordinator::<Owner, Phase, Phase, Unit, Dimension>::try_new(
                OperationControl::default(),
                limits,
                &[],
            )
            .unwrap();
        coordinator
            .report_progress(Phase::Final, Unit::Work, 1, None)
            .unwrap();
        let actual = crate::ledger::capacity_bytes(&coordinator.progress).unwrap();
        assert_eq!(coordinator.progress_evidence_bytes, actual);
        let expected_administration = coordinator.known_administrative_bytes().unwrap();
        coordinator.progress_evidence_bytes = if overcounted { actual + 1 } else { actual - 1 };
        let (snapshot, cause) = coordinator.take_terminal_snapshot();
        assert_eq!(cause, Some(LedgerCause::FinalSnapshotShapeMismatch));
        assert_eq!(
            snapshot.current_administrative_bytes(),
            expected_administration
        );
        assert!(!snapshot.has_exact_administrative_coverage());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ReportPhase {
    Prepare,
    Finish,
}

impl ProgressPhase for ReportPhase {
    fn order(self) -> u32 {
        match self {
            Self::Prepare => 0,
            Self::Finish => 1,
        }
    }

    fn stable_id(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Finish => "finish",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ReportUnit {
    First,
    Second,
    Third,
    Fourth,
    Fifth,
}

impl ProgressUnit for ReportUnit {
    fn stable_id(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Second => "second",
            Self::Third => "third",
            Self::Fourth => "fourth",
            Self::Fifth => "fifth",
        }
    }
}

#[test]
fn terminal_progress_delivers_and_cancels_without_dynamic_evidence_headroom() {
    for (decision, cancel_signal) in [
        (ProgressDecision::Continue, false),
        (ProgressDecision::Cancel, false),
        (ProgressDecision::Continue, true),
    ] {
        let polls = Arc::new(AtomicUsize::new(0));
        let observed = Arc::new(Mutex::new(None));
        let events = Arc::clone(&observed);
        let token = crate::CancellationToken::new();
        let from_observer = token.clone();
        let control = OperationControl::default()
            .with_cancellation(ViewCancellation {
                token: token.clone(),
                polls: Arc::clone(&polls),
            })
            .with_progress_limits(crate::ProgressDeliveryLimits::new(0, 0, u64::MAX))
            .with_progress_observer(move |event| {
                assert!(events.lock().unwrap().replace(event).is_none());
                if cancel_signal {
                    from_observer.cancel();
                }
                decision
            });
        let mut coordinator = ViewDynamicCoordinator::try_new(
            control,
            LedgerLimits::new(0, [])
                .unwrap()
                .try_with_evidence_byte_limit(0)
                .unwrap(),
            &[],
        )
        .unwrap();
        let cause = if decision == ProgressDecision::Cancel {
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Observer,
            })
        } else if cancel_signal {
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            })
        } else {
            None
        };
        let expected = cause
            .clone()
            .map_or(Ok(()), |cause| Err(PublicationCause::Control(cause)));
        assert_eq!(
            coordinator
                .view()
                .try_prepare_terminal_control(FinalProgress::new(
                    ReportPhase::Finish,
                    ReportUnit::First,
                    2,
                )),
            expected
        );
        assert_eq!(coordinator.recorded_control_cause(), cause);
        let observed = observed.lock().unwrap();
        let event = observed
            .as_ref()
            .expect("final progress reached the observer");
        assert_eq!(event.phase(), ReportPhase::Finish);
        assert_eq!(event.unit(), ReportUnit::First);
        assert_eq!(event.completed(), 2);
        assert_eq!(event.total(), Some(2));
        assert_eq!(event.sequence(), 0);
        drop(observed);
        let expected_polls = if decision == ProgressDecision::Cancel {
            1
        } else {
            2
        };
        assert_eq!(polls.load(Ordering::SeqCst), expected_polls);
        assert_eq!(coordinator.control_state.delivery.next_sequence, 1);
        assert_eq!(coordinator.control_state.delivery.delivered_events, 0);
        assert_eq!(coordinator.control_state.delivery.delivered_bytes, 0);
        assert_eq!(
            coordinator.control_state.delivery.last_phase_order,
            Some(ReportPhase::Finish.order())
        );
        assert!(coordinator.progress.is_empty());
        assert_eq!(coordinator.progress.capacity(), 0);
        assert_eq!(coordinator.progress_evidence_bytes, 0);
        assert_eq!(coordinator.known_administrative_bytes(), Some(0));
        assert_eq!(
            coordinator
                .view()
                .try_prepare_terminal_control(FinalProgress::new(
                    ReportPhase::Prepare,
                    ReportUnit::Second,
                    9,
                )),
            expected
        );
        assert_eq!(polls.load(Ordering::SeqCst), expected_polls);
        let snapshot = if let Some(cause) = cause {
            token.cancel();
            assert_eq!(coordinator.poll(), Err(cause.clone()));
            let (failure, snapshot) = coordinator.finish().unwrap_err().into_parts();
            assert_eq!(failure, PublicationCause::Control(cause));
            snapshot
        } else {
            coordinator.finish().unwrap()
        };
        assert_eq!(snapshot.current_administrative_bytes(), 0);
        assert_eq!(snapshot.peak_administrative_bytes(), 0);
        assert!(snapshot.has_exact_administrative_coverage());
    }
}

#[test]
fn terminal_progress_without_an_observer_never_enters_the_dynamic_allocator() {
    let _guard = test_evidence_allocation_guard();
    let mut coordinator = ViewDynamicCoordinator::try_new(
        OperationControl::default(),
        LedgerLimits::new(0, []).unwrap(),
        &[],
    )
    .unwrap();
    let mut allocation_probe = ViewDynamicCoordinator::try_new(
        OperationControl::default(),
        LedgerLimits::new(0, []).unwrap(),
        &[],
    )
    .unwrap();
    test_fail_next_evidence_allocation();
    coordinator
        .view()
        .try_prepare_terminal_control(FinalProgress::new(
            ReportPhase::Finish,
            ReportUnit::First,
            1,
        ))
        .expect("completion does not allocate a progress history row");
    assert!(coordinator.progress.is_empty());
    assert_eq!(coordinator.progress.capacity(), 0);
    assert_eq!(coordinator.progress_evidence_bytes, 0);
    assert_eq!(coordinator.control_state.delivery.next_sequence, 0);
    assert_eq!(coordinator.known_administrative_bytes(), Some(0));
    assert!(matches!(
        allocation_probe.report_progress(ReportPhase::Prepare, ReportUnit::First, 1, None),
        Err(ControlCause::ProgressStorage {
            cause: ProgressStorageError::Evidence {
                cause: LedgerEvidenceError::AllocationFailed {
                    purpose: crate::LedgerEvidencePurpose::Progress,
                    requested_bytes,
                },
            },
        }) if requested_bytes > 0
    ));
}

#[test]
fn terminal_progress_reuses_history_and_keeps_final_delivery_outside_transient_limits() {
    for final_unit in [ReportUnit::First, ReportUnit::Second] {
        let observed = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::clone(&observed);
        let event_bytes = estimated_event_bytes(ReportPhase::Finish, ReportUnit::First);
        let control = OperationControl::default()
            .with_progress_limits(
                crate::ProgressDeliveryLimits::new(1, event_bytes, u64::MAX).with_max_states(1),
            )
            .with_progress_observer(move |event| {
                events.lock().unwrap().push(event);
                ProgressDecision::Continue
            });
        let mut coordinator =
            ViewDynamicCoordinator::try_new(control, LedgerLimits::new(0, []).unwrap(), &[])
                .unwrap();
        for completed in [1, 2] {
            coordinator
                .report_progress(ReportPhase::Finish, ReportUnit::First, completed, Some(2))
                .unwrap();
        }
        let capacity = coordinator.progress.capacity();
        let bytes = coordinator.progress_evidence_bytes;
        assert_eq!(coordinator.progress[0].1.last_delivered, Some(1));
        coordinator
            .view()
            .try_prepare_terminal_control(FinalProgress::new(ReportPhase::Finish, final_unit, 2))
            .unwrap();
        assert_eq!(coordinator.progress.len(), 1);
        assert_eq!(coordinator.progress.capacity(), capacity);
        assert_eq!(coordinator.progress_evidence_bytes, bytes);
        assert_eq!(coordinator.known_administrative_bytes(), Some(bytes));
        assert_eq!(
            coordinator.reported_progress(ReportPhase::Finish, ReportUnit::First),
            Some((2, Some(2)))
        );
        assert_eq!(
            coordinator.progress[0].1.last_delivered,
            Some(if final_unit == ReportUnit::First {
                2
            } else {
                1
            })
        );
        assert_eq!(coordinator.control_state.delivery.delivered_events, 1);
        assert_eq!(
            coordinator.control_state.delivery.delivered_bytes,
            event_bytes
        );
        assert_eq!(coordinator.control_state.delivery.next_sequence, 2);
        let observed = observed.lock().unwrap();
        assert_eq!(observed.len(), 2);
        assert_eq!((observed[0].completed(), observed[0].sequence()), (1, 0));
        assert_eq!(observed[1].unit(), final_unit);
        assert_eq!(observed[1].total(), Some(2));
        assert_eq!((observed[1].completed(), observed[1].sequence()), (2, 1));
    }
}

#[test]
fn terminal_progress_checks_phase_and_existing_key_monotonicity_before_delivery() {
    for (phase, total, violation) in [
        (ReportPhase::Prepare, 6, ProgressViolation::PhaseRegressed),
        (
            ReportPhase::Finish,
            1,
            ProgressViolation::CompletedRegressed,
        ),
        (ReportPhase::Finish, 4, ProgressViolation::TotalRegressed),
    ] {
        let token = crate::CancellationToken::new();
        let mut coordinator = ViewDynamicCoordinator::try_new(
            OperationControl::default().with_cancellation(token.clone()),
            LedgerLimits::new(0, []).unwrap(),
            &[],
        )
        .unwrap();
        coordinator
            .report_progress(ReportPhase::Finish, ReportUnit::First, 2, Some(5))
            .unwrap();
        let bytes = coordinator.progress_evidence_bytes;
        let cause = ControlCause::InvalidProgress { violation };
        assert_eq!(
            coordinator
                .view()
                .try_prepare_terminal_control(FinalProgress::new(phase, ReportUnit::First, total)),
            Err(PublicationCause::Control(cause.clone()))
        );
        assert_eq!(coordinator.progress.len(), 1);
        assert_eq!(coordinator.progress_evidence_bytes, bytes);
        assert_eq!(coordinator.known_administrative_bytes(), Some(bytes));
        assert_eq!(
            coordinator.reported_progress(ReportPhase::Finish, ReportUnit::First),
            Some((2, Some(5)))
        );
        assert_eq!(coordinator.control_state.delivery.next_sequence, 0);
        token.cancel();
        assert_eq!(coordinator.poll(), Err(cause.clone()));
        assert_eq!(coordinator.recorded_control_cause(), Some(cause));
    }
}

#[test]
fn dynamic_progress_retains_its_actual_fifth_row_and_capacity_credit() {
    let mut coordinator = OperationCoordinator::<Owner, u8, ReportPhase, ReportUnit, u8>::try_new(
        OperationControl::default(),
        LedgerLimits::new(0, []).unwrap(),
        &[],
    )
    .unwrap();
    for unit in [
        ReportUnit::Fifth,
        ReportUnit::Second,
        ReportUnit::Fourth,
        ReportUnit::First,
        ReportUnit::Third,
    ] {
        coordinator
            .report_progress(ReportPhase::Prepare, unit, 1, Some(2))
            .unwrap();
    }
    assert_eq!(coordinator.progress.len(), 5);
    assert!(coordinator.progress.capacity() >= 5);
    let actual_bytes = crate::ledger::capacity_bytes(&coordinator.progress).unwrap();
    assert_eq!(coordinator.progress_evidence_bytes, actual_bytes);
    assert_eq!(coordinator.known_administrative_bytes(), Some(actual_bytes));
    for unit in [
        ReportUnit::First,
        ReportUnit::Second,
        ReportUnit::Third,
        ReportUnit::Fourth,
        ReportUnit::Fifth,
    ] {
        assert_eq!(
            coordinator.reported_progress(ReportPhase::Prepare, unit),
            Some((1, Some(2)))
        );
    }
    let snapshot = coordinator.finish().unwrap();
    assert_eq!(snapshot.current_administrative_bytes(), actual_bytes);
    assert!(snapshot.has_exact_administrative_coverage());
}

type ViewDynamicCoordinator = DynamicOperationCoordinator<Owner, u8, ReportPhase, ReportUnit, u8>;
fn coordinator_view_owners(
    first_control: OperationControl<ReportPhase, ReportUnit>,
    second_control: OperationControl<ReportPhase, ReportUnit>,
) -> (ViewDynamicCoordinator, ViewDynamicCoordinator) {
    let policies = [6, 2, 5, 1, 4, 3]
        .map(|dimension| (dimension, DimensionPolicy::reservable_bytes(32, 32, 0, 64)));
    let owner = |control| {
        ViewDynamicCoordinator::try_new(
            control,
            LedgerLimits::new(64, policies).unwrap(),
            &[3, 1, 2],
        )
        .unwrap()
    };
    (owner(first_control), owner(second_control))
}

struct ViewCancellation {
    token: crate::CancellationToken,
    polls: Arc<AtomicUsize>,
}

impl crate::CancellationSignal for ViewCancellation {
    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::SeqCst);
        self.token.is_cancelled()
    }
}

#[test]
fn coordinator_views_split_the_actual_progress_poll_work_and_storage_owners() {
    let polls = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(Mutex::new(Vec::new()));
    let control = || {
        let observed = Arc::clone(&events);
        OperationControl::default()
            .with_cancellation(ViewCancellation {
                token: crate::CancellationToken::new(),
                polls: Arc::clone(&polls),
            })
            .with_progress_observer(move |event: ProgressEvent<ReportPhase, ReportUnit>| {
                observed
                    .lock()
                    .unwrap()
                    .push((event.completed(), event.sequence()));
                ProgressDecision::Continue
            })
    };
    let (mut dynamic, mut sibling) = coordinator_view_owners(control(), control());
    let reservations = [dynamic.view(), sibling.view()].map(|mut view| {
        let entry_polls = polls.load(Ordering::SeqCst);
        view.poll().unwrap();
        assert_eq!(view.recorded_control_cause(), None);
        assert_eq!(view.ledger_read().dimension_count(), 6);
        view.reborrow()
            .report_progress(ReportPhase::Prepare, ReportUnit::First, 1, Some(2))
            .unwrap();
        let (mut poll, mut progress, ledger) = view.into_exclusive_progress_and_ledger();
        let (mut work, mut storage) = ledger.into_exclusive().unwrap();
        let layout = work.bind([1]).unwrap();
        let mut frame = layout
            .admit_observed(&mut work.work, [2], crate::ledger::WorkLane::Producer)
            .unwrap();
        frame
            .complete_batch_with_outcome(&layout, &mut work.work, [1])
            .into_result()
            .unwrap();
        let mut reservation = storage.reserve(1, 1, 7).unwrap();
        storage.resize(&mut reservation, 9).unwrap();
        poll.reborrow().poll().unwrap();
        progress
            .report_progress(
                &mut poll,
                &mut storage,
                ReportPhase::Prepare,
                ReportUnit::First,
                2,
                Some(2),
            )
            .unwrap();
        assert_eq!(work.counters(1).unwrap(), (2, 1, 1));
        assert_eq!(frame.remaining, [1]);
        assert_eq!(progress.progress.len(), 1);
        assert_eq!(storage.planning_state().current_live_bytes(), 9);
        frame
            .complete_batch_with_outcome(&layout, &mut work.work, [1])
            .into_result()
            .unwrap();
        frame.resolve(&layout, &mut work.work, false).unwrap();
        work.check_quiescent().unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), entry_polls + 4);
        reservation
    });
    dynamic.validate_live_reservation(&reservations[0]).unwrap();
    assert_eq!(
        dynamic.validate_live_reservation(&reservations[1]),
        Err(LedgerCause::OwnerMismatch)
    );
    {
        let (_, storage) = sibling.retained_ledger_mut().view().into_internal();
        storage.validate_live_owner(&reservations[1]).unwrap();
        assert_eq!(
            storage.validate_live_owner(&reservations[0]),
            Err(LedgerCause::OwnerMismatch)
        );
    }
    for view in [dynamic.view(), sibling.view()] {
        let evidence = view.ledger_read().dimension_evidence(1).unwrap();
        assert_eq!((evidence.attempted(), evidence.consumed()), (2, 2));
        assert_eq!(evidence.current_live_bytes(), 9);
    }
    drop(reservations);
    for view in [dynamic.view(), sibling.view()] {
        let evidence = view.ledger_read().dimension_evidence(1).unwrap();
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.peak_live_bytes(), 9);
    }
    assert_eq!(
        dynamic.reported_progress(ReportPhase::Prepare, ReportUnit::First),
        Some((2, Some(2)))
    );
    assert_eq!(
        sibling.reported_progress(ReportPhase::Prepare, ReportUnit::First),
        Some((2, Some(2)))
    );
    assert_eq!(
        dynamic.progress_evidence_bytes,
        crate::ledger::capacity_bytes(&dynamic.progress).unwrap()
    );
    assert_eq!(
        events.lock().unwrap().as_slice(),
        [(1, 0), (2, 1), (1, 0), (2, 1)]
    );
}

#[test]
fn consuming_coordinator_views_only_exempt_preexisting_terminal_causes() {
    let cause = ControlCause::Cancelled {
        origin: CancellationOrigin::Signal,
    };
    for preexisting in [false, true] {
        let polls = Arc::new(AtomicUsize::new(0));
        let tokens = [
            crate::CancellationToken::new(),
            crate::CancellationToken::new(),
        ];
        let control = |token: &crate::CancellationToken| {
            OperationControl::default().with_cancellation(ViewCancellation {
                token: token.clone(),
                polls: Arc::clone(&polls),
            })
        };
        let (mut dynamic, mut sibling) =
            coordinator_view_owners(control(&tokens[0]), control(&tokens[1]));
        for (mut view, token) in [dynamic.view(), sibling.view()].into_iter().zip(tokens) {
            let entry_polls = polls.load(Ordering::SeqCst);
            if preexisting {
                token.cancel();
                assert_eq!(view.poll(), Err(cause.clone()));
            }
            {
                let (mut poll, ledger) = view.reborrow().into_poll_and_ledger();
                assert_eq!(
                    poll.poll(),
                    if preexisting {
                        Err(cause.clone())
                    } else {
                        Ok(())
                    }
                );
                ledger.check_work_quiescent().unwrap();
            }
            let (mut poll, ledger) = view.into_terminal_poll_and_ledger();
            token.cancel();
            let expected = if preexisting {
                Ok(())
            } else {
                Err(cause.clone())
            };
            assert_eq!(poll.poll(), expected);
            assert_eq!(poll.poll(), expected);
            assert_eq!(poll.recorded_control_cause(), Some(cause.clone()));
            ledger.check_work_quiescent().unwrap();
            assert_eq!(
                polls.load(Ordering::SeqCst),
                entry_polls + if preexisting { 1 } else { 2 }
            );
        }
        assert_eq!(dynamic.recorded_control_cause(), Some(cause.clone()));
        assert_eq!(sibling.recorded_control_cause(), Some(cause.clone()));
    }
}

#[test]
fn coordinator_view_final_control_keeps_both_polls_and_never_replays_delivery() {
    for cancel in [false, true] {
        let polls = Arc::new(AtomicUsize::new(0));
        let events = Arc::new(AtomicUsize::new(0));
        let control = || {
            let token = crate::CancellationToken::new();
            let observer_token = token.clone();
            let observed = Arc::clone(&events);
            OperationControl::default()
                .with_cancellation(ViewCancellation {
                    token,
                    polls: Arc::clone(&polls),
                })
                .with_progress_observer(move |_: ProgressEvent<ReportPhase, ReportUnit>| {
                    observed.fetch_add(1, Ordering::SeqCst);
                    if cancel {
                        observer_token.cancel();
                    }
                    ProgressDecision::Continue
                })
        };
        let (mut dynamic, mut sibling) = coordinator_view_owners(control(), control());
        for mut view in [dynamic.view(), sibling.view()] {
            let entry_polls = polls.load(Ordering::SeqCst);
            let entry_events = events.load(Ordering::SeqCst);
            let cause = cancel.then_some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            });
            let expected = cause
                .clone()
                .map_or(Ok(()), |cause| Err(PublicationCause::Control(cause)));
            assert_eq!(
                view.try_prepare_terminal_control(FinalProgress::new(
                    ReportPhase::Finish,
                    ReportUnit::First,
                    2
                )),
                expected
            );
            assert_eq!(view.recorded_control_cause(), cause);
            assert_eq!(
                view.ledger_mut().ensure_work_open(),
                Err(LedgerCause::PublicationAlreadyPending)
            );
            view.close_for_terminal_extraction().unwrap();
            assert_eq!(
                view.ledger_mut().ensure_work_open(),
                Err(LedgerCause::PublicationAlreadyCompleted)
            );
            assert_eq!(
                view.try_prepare_terminal_control(FinalProgress::new(
                    ReportPhase::Prepare,
                    ReportUnit::Second,
                    9
                )),
                expected
            );
            assert_eq!(polls.load(Ordering::SeqCst), entry_polls + 2);
            assert_eq!(events.load(Ordering::SeqCst), entry_events + 1);
        }
        assert_eq!(
            dynamic.reported_progress(ReportPhase::Finish, ReportUnit::First),
            None
        );
        assert_eq!(
            sibling.reported_progress(ReportPhase::Finish, ReportUnit::First),
            None
        );
        assert_eq!(
            dynamic.reported_progress(ReportPhase::Prepare, ReportUnit::Second),
            None
        );
        assert_eq!(
            sibling.reported_progress(ReportPhase::Prepare, ReportUnit::Second),
            None
        );
    }
}
