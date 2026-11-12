use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreReservation, RetainedStoreSharePlan, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, DimensionPolicy, FinalProgress,
    LedgerLimits, OperationControl, OperationOwner, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits, ProgressDecision,
    ProgressEvent, ProgressObserver, ProgressPhase, ProgressUnit, StoreRuntimeError,
    StoreTerminalCause,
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

type Reservation = RetainedStoreReservation<Owner, Dimension>;
type Direct = DirectStoreOperation<Owner, Phase, Unit, Dimension>;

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
                    DimensionPolicy::reservable_bytes(0, 0, 4096),
                ),
                (Dimension::Work, DimensionPolicy::counter(64, 64)),
            ]
            .into_iter(),
        )
        .unwrap(),
        account,
        RetainedStoreSharePlan::new(Dimension::Work as usize, Dimension::Work as usize),
        StoreExecutionPolicy {
            work_dimension: Dimension::Work as usize,
            scratch_dimension: Dimension::Bytes as usize,
            retained_dimension: Dimension::Bytes as usize,
            semantic_bytes_dimension: None,
        },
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
        if let Some(reservation) = reservation {
            reservation.release_storage([0_u8; 64]);
        }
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

    let finished = direct_operation(control)
        .finish_without_output(None, final_progress())
        .unwrap();
    assert_eq!(
        finished.control_cause,
        Some(ControlCause::CancellationSignalPanicked)
    );
    assert_eq!(observer_drops.load(Ordering::SeqCst), 1);
    assert_eq!(cancellation_drops.load(Ordering::SeqCst), 1);
    assert_eq!(events.load(Ordering::SeqCst), 1);
    assert!(polls.load(Ordering::SeqCst) > 0);
    let snapshot = finished.snapshot.as_ref();
    assert_eq!(snapshot.current_live_bytes(), 0);
    assert_eq!(snapshot.active_reservations(), 0);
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
        let mut operation = direct_operation(control);
        let baseline = operation
            .with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|context| {
                let before = context
                    .dimension_state(Dimension::Bytes as usize)?
                    .live_bytes();
                *reservation.lock().unwrap() = Some(context.services().reserve_retained(
                    Dimension::Bytes as usize,
                    64,
                    1,
                )?);
                assert_eq!(
                    context
                        .dimension_state(Dimension::Bytes as usize)?
                        .live_bytes(),
                    before + 64
                );
                Ok(before)
            })
            .unwrap();
        let finished = operation
            .finish_without_output(None, final_progress())
            .unwrap();
        assert_eq!(
            finished.control_cause,
            panic_on_drop.then_some(ControlCause::ObserverPanicked)
        );
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert!(reservation.lock().unwrap().is_none());
        let snapshot = finished.snapshot.as_ref();
        assert_eq!(snapshot.current_live_bytes(), 0);
        assert_eq!(snapshot.active_reservations(), 0);

        let bytes = snapshot.dimension(Dimension::Bytes as usize).unwrap();
        assert_eq!(bytes.current_live_bytes(), 0);
        assert!(bytes.peak_live_bytes() >= baseline + 64);
    }
}

#[test]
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
            actions.work_counters(Dimension::Work as usize)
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
        .dimension(Dimension::Work as usize)
        .unwrap();
    assert_eq!(
        (work.attempted(), work.consumed()),
        (initial.0 + 2, initial.1 + 2)
    );
    assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
    assert_eq!(events.load(Ordering::SeqCst), 1);
}
