use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreSharePlan, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, DimensionPolicy, FinalProgress,
    LedgerCause, LedgerLimits, LiveReservation, OperationControl, OperationCoordinator,
    OperationFinishError, OperationOwner, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits, ProgressDecision,
    ProgressEvent, ProgressObserver, ProgressPhase, ProgressUnit, PublicationCause,
    StoreRuntimeError, StoreTerminalCause,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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
    Bytes,
    Work,
}

type Coordinator = OperationCoordinator<Owner, Phase, Phase, Unit, Dimension>;
type Reservation = LiveReservation<Owner, Phase, Dimension>;
type Direct = DirectStoreOperation<Owner, Phase, Unit, Phase, Dimension>;

fn coordinator(control: OperationControl<Phase, Unit>) -> Coordinator {
    let limits = LedgerLimits::new(
        1024,
        [
            (
                Dimension::Bytes,
                DimensionPolicy::reservable_bytes(1024, 1024, 1024, 1024),
            ),
            (Dimension::Work, DimensionPolicy::counter(64, 64, 8)),
        ],
    )
    .expect("valid disposal test policy");
    Coordinator::try_new(control, limits, &[Phase::Final]).expect("complete phase catalog")
}

fn direct_operation(control: OperationControl<Phase, Unit>) -> Direct {
    let account = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap()
    .try_create_account(PhysicalStorageAccountLimits::new(4096, 16).unwrap())
    .unwrap();
    Direct::try_new(
        control,
        LedgerLimits::new(
            4096,
            [
                (
                    Dimension::Bytes,
                    DimensionPolicy::reservable_bytes(0, 0, 0, 4096),
                ),
                (Dimension::Work, DimensionPolicy::counter(64, 64, 0)),
            ],
        )
        .unwrap(),
        &[Phase::Final],
        account,
        RetainedStoreSharePlan::new(Dimension::Work, Dimension::Work),
        StoreExecutionPolicy {
            phase: Phase::Final,
            work_dimension: Dimension::Work,
            scratch_dimension: Dimension::Bytes,
            retained_dimension: Dimension::Bytes,
            semantic_bytes_dimension: None,
        },
        Phase::Final,
    )
    .unwrap()
}

fn final_progress() -> FinalProgress<Phase, Unit> {
    FinalProgress::new(Phase::Final, Unit::Work, 1)
}

struct PanickingDropObserver {
    events: Arc<AtomicUsize>,
    drops: Arc<AtomicUsize>,
}

impl ProgressObserver<Phase, Unit> for PanickingDropObserver {
    fn observe(&mut self, _: ProgressEvent<Phase, Unit>) -> ProgressDecision {
        self.events.fetch_add(1, Ordering::SeqCst);
        ProgressDecision::Continue
    }
}

impl Drop for PanickingDropObserver {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
        panic!("observer destructor failure must be reconciled before publication");
    }
}

struct PanickingDropCancellation {
    polls: Arc<AtomicUsize>,
    drops: Arc<AtomicUsize>,
}

impl CancellationSignal for PanickingDropCancellation {
    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::SeqCst);
        false
    }
}

impl Drop for PanickingDropCancellation {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
        panic!("cancellation destructor failure must be reconciled before publication");
    }
}

struct ReleasingObserver {
    reservation: Arc<Mutex<Option<Reservation>>>,
    drops: Arc<AtomicUsize>,
    panic_on_drop: bool,
}

impl ProgressObserver<Phase, Unit> for ReleasingObserver {
    fn observe(&mut self, _: ProgressEvent<Phase, Unit>) -> ProgressDecision {
        ProgressDecision::Continue
    }
}

impl Drop for ReleasingObserver {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
        let reservation = self
            .reservation
            .lock()
            .expect("callback reservation slot")
            .take();
        drop(reservation);
        assert!(
            !self.panic_on_drop,
            "observer failed after releasing its storage"
        );
    }
}

#[test]
fn observer_disposal_failure_rejects_direct_completion_and_drops_once() {
    let events = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let control = OperationControl::default().with_progress_observer(PanickingDropObserver {
        events: Arc::clone(&events),
        drops: Arc::clone(&drops),
    });
    let finished = direct_operation(control)
        .finish_without_output(None, final_progress())
        .unwrap();
    assert_eq!(finished.control_cause, Some(ControlCause::ObserverPanicked));
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(_)
    ));
    assert!(finished.output.is_none());
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(events.load(Ordering::SeqCst), 1);
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
    assert_eq!(finished.snapshot.as_ref().active_reservations(), 0);
    assert_eq!(
        finished
            .snapshot
            .as_ref()
            .dimension(Dimension::Work)
            .unwrap()
            .committed(),
        0
    );
    drop(finished);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(events.load(Ordering::SeqCst), 1);
}

#[test]
fn cancellation_disposal_failure_rejects_direct_completion_and_drops_once() {
    let events = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&events);
    let polls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let control = OperationControl::default()
        .with_cancellation(PanickingDropCancellation {
            polls: Arc::clone(&polls),
            drops: Arc::clone(&drops),
        })
        .with_progress_observer(move |_: ProgressEvent<Phase, Unit>| {
            observed.fetch_add(1, Ordering::SeqCst);
            ProgressDecision::Continue
        });
    let finished = direct_operation(control)
        .finish_without_output(None, final_progress())
        .unwrap();
    assert_eq!(
        finished.control_cause,
        Some(ControlCause::CancellationSignalPanicked)
    );
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(_)
    ));
    assert!(finished.output.is_none());
    assert!(polls.load(Ordering::SeqCst) > 0);
    let final_polls = polls.load(Ordering::SeqCst);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(events.load(Ordering::SeqCst), 1);
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
    assert_eq!(
        finished
            .snapshot
            .as_ref()
            .dimension(Dimension::Work)
            .unwrap()
            .committed(),
        0
    );
    drop(finished);
    assert_eq!(polls.load(Ordering::SeqCst), final_polls);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(events.load(Ordering::SeqCst), 1);
}

#[test]
fn finish_reports_typed_disposal_failure_after_attempting_both_extension_drops() {
    let observer_drops = Arc::new(AtomicUsize::new(0));
    let cancellation_drops = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(AtomicUsize::new(0));
    let polls = Arc::new(AtomicUsize::new(0));
    let control = OperationControl::default()
        .with_cancellation(PanickingDropCancellation {
            polls: Arc::clone(&polls),
            drops: Arc::clone(&cancellation_drops),
        })
        .with_progress_observer(PanickingDropObserver {
            events: Arc::clone(&events),
            drops: Arc::clone(&observer_drops),
        });

    let mut coordinator = coordinator(control);
    let expected_administrative_bytes = coordinator
        .try_ledger_snapshot()
        .expect("evidence before extension disposal")
        .current_administrative_bytes();
    let failure: OperationFinishError<Phase, Dimension> = coordinator
        .finish()
        .expect_err("finish must return the contained extension disposal failure");
    assert_eq!(
        failure.cause(),
        &PublicationCause::Control(ControlCause::CancellationSignalPanicked)
    );
    assert_eq!(observer_drops.load(Ordering::SeqCst), 1);
    assert_eq!(cancellation_drops.load(Ordering::SeqCst), 1);
    assert_eq!(events.load(Ordering::SeqCst), 0);
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    let (cause, snapshot) = failure.into_parts();
    assert_eq!(
        cause,
        PublicationCause::Control(ControlCause::CancellationSignalPanicked)
    );
    assert_eq!(snapshot.current_live_bytes(), 0);
    assert_eq!(snapshot.active_reservations(), 0);
    assert_eq!(
        snapshot.current_administrative_bytes(),
        expected_administrative_bytes
    );
}

#[test]
fn callback_owned_storage_is_released_before_success_or_failure_final_evidence() {
    for panic_on_drop in [false, true] {
        let reservation = Arc::new(Mutex::new(None));
        let drops = Arc::new(AtomicUsize::new(0));
        let control = OperationControl::default().with_progress_observer(ReleasingObserver {
            reservation: Arc::clone(&reservation),
            drops: Arc::clone(&drops),
            panic_on_drop,
        });
        let mut coordinator = coordinator(control);
        *reservation.lock().unwrap() = Some(
            coordinator
                .checkpoint()
                .reserve(Phase::Final, Dimension::Bytes, 64)
                .expect("callback-owned retained storage"),
        );
        let interim = coordinator.try_ledger_snapshot().unwrap();
        assert_eq!(interim.current_live_bytes(), 64);

        let snapshot = match coordinator.finish() {
            Ok(snapshot) => {
                assert!(!panic_on_drop);
                snapshot
            }
            Err(failure) => {
                assert!(panic_on_drop);
                let (cause, snapshot) = failure.into_parts();
                assert_eq!(
                    cause,
                    PublicationCause::Control(ControlCause::ObserverPanicked)
                );
                snapshot
            }
        };
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert!(reservation.lock().unwrap().is_none());
        assert_eq!(snapshot.current_live_bytes(), 0);
        assert_eq!(snapshot.peak_live_bytes(), 64);
        assert_eq!(snapshot.active_reservations(), 0);
        assert_eq!(
            snapshot.current_administrative_bytes(),
            interim.current_administrative_bytes()
        );
        assert_eq!(
            snapshot
                .dimension(Dimension::Bytes)
                .unwrap()
                .current_live_bytes(),
            0
        );
        assert_eq!(
            snapshot
                .dimension(Dimension::Bytes)
                .unwrap()
                .peak_live_bytes(),
            64
        );
        assert_eq!(
            snapshot.phase(Phase::Final).unwrap().current_live_bytes(),
            0
        );
    }
}

#[test]
fn finish_preserves_ledger_failure_and_its_non_normalized_snapshot() {
    let mut coordinator = coordinator(OperationControl::default());
    let reservation = coordinator
        .checkpoint()
        .reserve(Phase::Final, Dimension::Bytes, 64)
        .expect("independently retained live storage");
    let failure: OperationFinishError<Phase, Dimension> = coordinator
        .finish()
        .expect_err("live storage cannot become a clean final snapshot");
    assert_eq!(
        failure.cause(),
        &PublicationCause::Ledger(LedgerCause::LiveReservationsRemain { bytes: 64 })
    );
    assert_eq!(failure.snapshot().current_live_bytes(), 64);
    assert_eq!(failure.snapshot().active_reservations(), 1);
    drop(reservation);
    assert_eq!(failure.snapshot().current_live_bytes(), 64);
}

#[test]
#[allow(
    clippy::result_large_err,
    reason = "the fixture observes the original prefix without allocating error wrappers"
)]
fn final_cancellation_preserves_the_ordinary_completed_prefix_without_output() {
    let events = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&events);
    let control =
        OperationControl::default().with_progress_observer(move |_: ProgressEvent<Phase, Unit>| {
            observed.fetch_add(1, Ordering::SeqCst);
            ProgressDecision::Cancel
        });
    let mut operation = direct_operation(control);
    let initial = operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            actions.work_counters(Dimension::Work)
        })
        .unwrap();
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
        .finish_without_output(None, final_progress())
        .unwrap();
    assert_eq!(
        finished.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Observer
        })
    );
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(_)
    ));
    let work = finished
        .snapshot
        .as_ref()
        .dimension(Dimension::Work)
        .unwrap();
    assert_eq!(
        (work.attempted(), work.consumed()),
        (initial.0 + 2, initial.1 + 2)
    );
    assert_eq!(work.pending_publication(), 0);
    assert_eq!(work.committed(), 0);
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
    assert_eq!(events.load(Ordering::SeqCst), 1);
}
