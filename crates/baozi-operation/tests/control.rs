use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationOrigin, CancellationToken, ControlCause, DimensionPolicy, FinalProgress,
    LedgerCause, LedgerEvidenceError, LedgerEvidencePurpose, LedgerLimits, LedgerLimitsError,
    OperationControl, OperationOwner, ProgressDecision, ProgressDeliveryLimits, ProgressEvent,
    ProgressObserver, ProgressPhase, ProgressStorageError, ProgressUnit, ProgressViolation,
    StoreRuntimeError,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

struct PanickingCancellation;
struct PanickingDropCancellation;
struct DropOnlyCancellation;
struct PanickingDropObserver;
struct DropOnlyObserver;

struct PanickingDropPayload;

impl Drop for PanickingDropPayload {
    fn drop(&mut self) {
        panic!("panic payload drop must never run");
    }
}

impl Drop for PanickingDropCancellation {
    fn drop(&mut self) {
        panic!("panicking cancellation drop must be contained");
    }
}

impl Drop for PanickingDropObserver {
    fn drop(&mut self) {
        panic!("panicking observer drop must be contained");
    }
}

impl Drop for DropOnlyCancellation {
    fn drop(&mut self) {
        panic!("cancellation drop must be contained");
    }
}

impl Drop for DropOnlyObserver {
    fn drop(&mut self) {
        panic!("observer drop must be contained");
    }
}

#[derive(Debug)]
struct TestOwner;

impl OperationOwner for TestOwner {}

impl baozi_operation::CancellationSignal for PanickingCancellation {
    fn is_cancelled(&self) -> bool {
        panic!("cancellation panic")
    }
}

impl baozi_operation::CancellationSignal for PanickingDropCancellation {
    fn is_cancelled(&self) -> bool {
        std::panic::panic_any(PanickingDropPayload)
    }
}

impl baozi_operation::CancellationSignal for DropOnlyCancellation {
    fn is_cancelled(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Acquire,
    Parse,
}

impl ProgressPhase for Phase {
    fn order(self) -> u32 {
        match self {
            Self::Acquire => 0,
            Self::Parse => 1,
        }
    }

    fn stable_id(self) -> &'static str {
        match self {
            Self::Acquire => "acquire",
            Self::Parse => "parse",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Unit {
    Bytes,
    Records,
    Nodes,
}

impl ProgressUnit for Unit {
    fn stable_id(self) -> &'static str {
        match self {
            Self::Bytes => "bytes",
            Self::Records => "records",
            Self::Nodes => "nodes",
        }
    }
}

#[derive(Clone)]
struct RecordingObserver {
    events: Arc<Mutex<Vec<ProgressEvent<Phase, Unit>>>>,
    decision: ProgressDecision,
}

impl ProgressObserver<Phase, Unit> for RecordingObserver {
    fn observe(&mut self, event: ProgressEvent<Phase, Unit>) -> ProgressDecision {
        self.events.lock().expect("recording lock").push(event);
        self.decision
    }
}

#[derive(Default)]
struct ParallelObserverProbe {
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    calls: AtomicUsize,
    nested_runs: AtomicUsize,
    callback_threads: Mutex<HashSet<thread::ThreadId>>,
}

impl ParallelObserverProbe {
    fn enter(&self) -> ObserverCallGuard<'_> {
        let in_flight = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(in_flight, Ordering::SeqCst);
        self.callback_threads
            .lock()
            .expect("callback thread set is not poisoned")
            .insert(thread::current().id());
        ObserverCallGuard {
            in_flight: &self.in_flight,
        }
    }
}

struct ObserverCallGuard<'probe> {
    in_flight: &'probe AtomicUsize,
}

impl Drop for ObserverCallGuard<'_> {
    fn drop(&mut self) {
        let previous = self.in_flight.fetch_sub(1, Ordering::SeqCst);
        debug_assert!(previous > 0, "observer in-flight count must not underflow");
    }
}

struct ParallelObserver {
    probe: Arc<ParallelObserverProbe>,
    panic_on_call: Option<usize>,
}

impl ProgressObserver<Phase, Unit> for ParallelObserver {
    fn observe(&mut self, _event: ProgressEvent<Phase, Unit>) -> ProgressDecision {
        let _call_guard = self.probe.enter();
        let call = self.probe.calls.fetch_add(1, Ordering::SeqCst) + 1;

        let mut nested = operation(OperationControl::default());
        report(&mut nested, Phase::Acquire, Unit::Bytes, 1, Some(1))
            .expect("nested operation remains independent during callback delivery");
        self.probe.nested_runs.fetch_add(1, Ordering::SeqCst);
        thread::yield_now();

        assert_ne!(self.panic_on_call, Some(call), "parallel observer panic");
        ProgressDecision::Continue
    }
}

impl ProgressObserver<Phase, Unit> for PanickingDropObserver {
    fn observe(&mut self, _event: ProgressEvent<Phase, Unit>) -> ProgressDecision {
        std::panic::panic_any(PanickingDropPayload)
    }
}

impl ProgressObserver<Phase, Unit> for DropOnlyObserver {
    fn observe(&mut self, _event: ProgressEvent<Phase, Unit>) -> ProgressDecision {
        ProgressDecision::Continue
    }
}

type Operation = DirectStoreOperation<TestOwner, Phase, Unit, u8>;

fn operation(control: OperationControl<Phase, Unit>) -> Operation {
    operation_with_evidence_limit(control, baozi_operation::DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT)
}

fn operation_with_evidence_limit(
    control: OperationControl<Phase, Unit>,
    evidence_limit: u64,
) -> Operation {
    try_operation_with_evidence_limit(control, evidence_limit).expect("operation evidence fits")
}

fn try_operation_with_evidence_limit(
    control: OperationControl<Phase, Unit>,
    evidence_limit: u64,
) -> Result<Operation, LedgerEvidenceError> {
    let limits = LedgerLimits::with_evidence_byte_limit(
        u64::MAX,
        evidence_limit,
        [
            (0, DimensionPolicy::reservable_bytes(0, 0, u64::MAX)),
            (1, DimensionPolicy::counter(u64::MAX, u64::MAX)),
        ]
        .into_iter(),
    )
    .map_err(|cause| match cause {
        LedgerLimitsError::Evidence { cause } => cause,
        other => panic!("unexpected ledger limits failure: {other:?}"),
    })?;
    Operation::try_new(
        control,
        limits,
        StoreExecutionPolicy {
            work_dimension: 1,
            scratch_dimension: 0,
            retained_dimension: 0,
            semantic_bytes_dimension: None,
        },
    )
    .map_err(|cause| match cause {
        StoreRuntimeError::Ledger(LedgerCause::Evidence { cause }) => cause,
        other => panic!("unexpected operation startup failure: {other:?}"),
    })
}

const PROGRESS_STATES: [(Phase, Unit); 5] = [
    (Phase::Acquire, Unit::Bytes),
    (Phase::Acquire, Unit::Records),
    (Phase::Acquire, Unit::Nodes),
    (Phase::Parse, Unit::Bytes),
    (Phase::Parse, Unit::Records),
];

fn evidence_limit_for_progress_states(count: usize) -> u64 {
    // Find an admission boundary through typed refusals, without inspecting terminal audits.
    let mut limit = 0;
    loop {
        let error = match try_operation_with_evidence_limit(
            OperationControl::default()
                .with_progress_observer(|_: ProgressEvent<Phase, Unit>| ProgressDecision::Continue),
            limit,
        ) {
            Ok(mut owner) => {
                let error = PROGRESS_STATES[..count]
                    .iter()
                    .find_map(|&(phase, unit)| report(&mut owner, phase, unit, 1, None).err());
                match error {
                    None => return limit,
                    Some(ControlCause::ProgressStorage {
                        cause: ProgressStorageError::Evidence { cause },
                    }) => cause,
                    Some(other) => panic!("unexpected progress failure: {other:?}"),
                }
            }
            Err(cause) => cause,
        };
        match error {
            LedgerEvidenceError::LimitExceeded { value, .. } => {
                assert!(
                    value > limit,
                    "evidence refusal must identify additional capacity"
                );
                limit = value;
            }
            other => panic!("unexpected evidence failure: {other:?}"),
        }
    }
}

fn control_error(cause: StoreRuntimeError<u8>) -> ControlCause {
    match cause {
        StoreRuntimeError::Control(cause) => cause,
        other => panic!("expected the original control failure, got {other:?}"),
    }
}

fn report(
    owner: &mut Operation,
    phase: Phase,
    unit: Unit,
    completed: u64,
    total: Option<u64>,
) -> Result<(), ControlCause> {
    owner
        .with_exclusive_execution::<_, StoreRuntimeError<u8>>(|context| {
            context.report_progress(phase, unit, completed, total)
        })
        .map_err(control_error)
}

fn poll(owner: &mut Operation) -> Result<(), ControlCause> {
    owner.poll().map_err(control_error)
}

fn final_progress() -> FinalProgress<Phase, Unit> {
    FinalProgress::new(Phase::Parse, Unit::Records, 10)
}

fn run_parallel_progress_workers(
    coordinator: &Arc<Mutex<Operation>>,
    worker_count: usize,
) -> Vec<Result<(), ControlCause>> {
    let total = u64::try_from(worker_count).expect("worker count fits progress total");
    let start = Arc::new(Barrier::new(worker_count));
    let completed = Arc::new(AtomicUsize::new(0));
    let workers = (0..worker_count)
        .map(|_| {
            let coordinator = Arc::clone(coordinator);
            let start = Arc::clone(&start);
            let completed = Arc::clone(&completed);
            thread::spawn(move || {
                start.wait();
                let mut coordinator = coordinator
                    .lock()
                    .expect("coordinator lock is not poisoned");
                let completed =
                    u64::try_from(completed.fetch_add(1, Ordering::SeqCst) + 1).unwrap();
                report(
                    &mut coordinator,
                    Phase::Parse,
                    Unit::Records,
                    completed,
                    Some(total),
                )
            })
        })
        .collect::<Vec<_>>();

    workers
        .into_iter()
        .map(|worker| worker.join().expect("parallel worker must not panic"))
        .collect()
}

#[test]
fn absent_control_is_a_no_op() {
    let limits = ProgressDeliveryLimits::new(0, 0, u64::MAX).with_max_states(1);
    let evidence_limit = evidence_limit_for_progress_states(0);
    let mut coordinator = operation_with_evidence_limit(
        OperationControl::default().with_progress_limits(limits),
        evidence_limit,
    );

    poll(&mut coordinator).expect("no-op control remains active");
    for (phase, unit, completed, total) in [
        (Phase::Parse, Unit::Records, 2, Some(4)),
        (Phase::Parse, Unit::Records, 0, None),
        (Phase::Acquire, Unit::Bytes, 1, None),
        (Phase::Acquire, Unit::Nodes, u64::MAX, Some(0)),
    ] {
        report(&mut coordinator, phase, unit, completed, total)
            .expect("unobserved progress needs neither validation nor state or evidence headroom");
    }
    let finished = coordinator
        .finish_without_output(None, final_progress())
        .unwrap();
    assert_eq!(finished.control_cause, None);
    assert_eq!(
        finished.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
}

#[test]
fn semantic_progress_state_count_is_fallibly_bounded_and_latched() {
    let limits = ProgressDeliveryLimits::new(8, 1024, 1).with_max_states(1);
    let mut coordinator = operation(
        OperationControl::default()
            .with_progress_observer(|_: ProgressEvent<Phase, Unit>| ProgressDecision::Continue)
            .with_progress_limits(limits),
    );
    report(&mut coordinator, Phase::Acquire, Unit::Bytes, 1, None)
        .expect("first semantic state fits");
    let expected = ControlCause::ProgressStorage {
        cause: ProgressStorageError::StateLimitExceeded { value: 2, limit: 1 },
    };
    assert_eq!(
        report(&mut coordinator, Phase::Acquire, Unit::Records, 1, None),
        Err(expected.clone())
    );
    assert_eq!(poll(&mut coordinator), Err(expected));
}

#[test]
fn semantic_progress_capacity_obeys_the_evidence_limit_and_latches() {
    let evidence_limit = evidence_limit_for_progress_states(0);
    let mut owner = operation_with_evidence_limit(
        OperationControl::default()
            .with_progress_observer(|_: ProgressEvent<Phase, Unit>| ProgressDecision::Continue),
        evidence_limit,
    );
    let error = report(&mut owner, Phase::Acquire, Unit::Bytes, 1, None).unwrap_err();
    assert!(matches!(error, ControlCause::ProgressStorage {
        cause: ProgressStorageError::Evidence {
            cause: LedgerEvidenceError::LimitExceeded {
                purpose: LedgerEvidencePurpose::Progress, limit, ..
            },
        },
    } if limit == evidence_limit));
    assert_eq!(poll(&mut owner), Err(error.clone()));
    let finished = owner.finish_without_output(None, final_progress()).unwrap();
    assert_eq!(finished.control_cause, Some(error));
}

#[test]
fn cancellation_is_monotonic_after_the_first_observation() {
    let cancellation = CancellationToken::new();
    let control = OperationControl::default().with_cancellation(cancellation.clone());
    let mut coordinator = operation(control);

    poll(&mut coordinator).expect("operation starts active");
    cancellation.cancel();

    let expected = ControlCause::Cancelled {
        origin: CancellationOrigin::Signal,
    };
    assert_eq!(
        report(
            &mut coordinator,
            Phase::Acquire,
            Unit::Bytes,
            u64::MAX,
            Some(0)
        ),
        Err(expected.clone())
    );
    assert_eq!(poll(&mut coordinator), Err(expected.clone()));
    assert_eq!(
        report(&mut coordinator, Phase::Parse, Unit::Records, 0, None),
        Err(expected)
    );
}

#[test]
fn progress_is_ordered_monotonic_and_serialized_by_the_coordinator() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver {
        events: Arc::clone(&events),
        decision: ProgressDecision::Continue,
    };
    let control = OperationControl::default().with_progress_observer(observer);
    let mut coordinator = operation(control);

    report(&mut coordinator, Phase::Acquire, Unit::Bytes, 2, Some(4)).expect("first event");
    report(&mut coordinator, Phase::Acquire, Unit::Bytes, 4, Some(4)).expect("completed phase");
    report(&mut coordinator, Phase::Parse, Unit::Records, 1, None).expect("later phase");

    let events = events.lock().expect("recording lock");
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].sequence(), 0);
    assert_eq!(events[1].sequence(), 1);
    assert_eq!(events[2].sequence(), 2);
    assert_eq!(events[2].phase(), Phase::Parse);
    assert_eq!(events[2].unit(), Unit::Records);
}

#[test]
fn parallel_workers_share_one_coordinator_without_concurrent_observer_calls() {
    const WORKER_COUNT: usize = 8;

    let probe = Arc::new(ParallelObserverProbe::default());
    let observer = ParallelObserver {
        probe: Arc::clone(&probe),
        panic_on_call: None,
    };
    let coordinator = Arc::new(Mutex::new(operation(
        OperationControl::default().with_progress_observer(observer),
    )));
    for result in run_parallel_progress_workers(&coordinator, WORKER_COUNT) {
        result.expect("parallel progress remains valid");
    }

    assert_eq!(probe.calls.load(Ordering::SeqCst), WORKER_COUNT);
    assert_eq!(probe.nested_runs.load(Ordering::SeqCst), WORKER_COUNT);
    assert_eq!(probe.in_flight.load(Ordering::SeqCst), 0);
    assert_eq!(probe.max_in_flight.load(Ordering::SeqCst), 1);
    assert_eq!(
        probe
            .callback_threads
            .lock()
            .expect("callback thread set is not poisoned")
            .len(),
        WORKER_COUNT,
        "every worker must deliver one callback through the shared coordinator"
    );
}

#[test]
fn parallel_observer_panic_is_typed_latched_and_preserves_nested_operation_access() {
    const WORKER_COUNT: usize = 8;
    const PANIC_ON_CALL: usize = 3;

    let probe = Arc::new(ParallelObserverProbe::default());
    let observer = ParallelObserver {
        probe: Arc::clone(&probe),
        panic_on_call: Some(PANIC_ON_CALL),
    };
    let coordinator = Arc::new(Mutex::new(operation(
        OperationControl::default().with_progress_observer(observer),
    )));
    let results = run_parallel_progress_workers(&coordinator, WORKER_COUNT);
    assert_eq!(
        results.iter().filter(|result| result.is_ok()).count(),
        PANIC_ON_CALL - 1
    );
    assert!(
        results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .all(|cause| *cause == ControlCause::ObserverPanicked)
    );

    assert_eq!(probe.calls.load(Ordering::SeqCst), PANIC_ON_CALL);
    assert_eq!(probe.nested_runs.load(Ordering::SeqCst), PANIC_ON_CALL);
    assert_eq!(probe.in_flight.load(Ordering::SeqCst), 0);
    assert_eq!(probe.max_in_flight.load(Ordering::SeqCst), 1);
    assert_eq!(
        poll(
            &mut coordinator
                .lock()
                .expect("coordinator lock is not poisoned")
        ),
        Err(ControlCause::ObserverPanicked)
    );
}

#[test]
fn invalid_progress_is_a_latched_control_cause() {
    let mut coordinator = operation(
        OperationControl::default()
            .with_progress_observer(|_: ProgressEvent<Phase, Unit>| ProgressDecision::Continue),
    );
    report(&mut coordinator, Phase::Parse, Unit::Records, 2, Some(4)).expect("initial progress");

    let error = report(&mut coordinator, Phase::Acquire, Unit::Bytes, 1, None)
        .expect_err("phase regression must fail");
    assert!(matches!(error, ControlCause::InvalidProgress { .. }));
    assert_eq!(poll(&mut coordinator), Err(error.clone()));
}

#[test]
fn progress_delivery_is_bounded_without_changing_reported_work() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver {
        events: Arc::clone(&events),
        decision: ProgressDecision::Continue,
    };
    let limits = ProgressDeliveryLimits::new(2, usize::MAX, 1);
    let control = OperationControl::default()
        .with_progress_observer(observer)
        .with_progress_limits(limits);
    let mut coordinator = operation(control);

    for completed in 1..=8 {
        report(
            &mut coordinator,
            Phase::Parse,
            Unit::Records,
            completed,
            Some(8),
        )
        .expect("delivery caps do not abort semantic work");
    }

    assert_eq!(events.lock().expect("recording lock").len(), 2);
    assert!(matches!(
        report(&mut coordinator, Phase::Parse, Unit::Records, 7, Some(8)),
        Err(ControlCause::InvalidProgress {
            violation: ProgressViolation::CompletedRegressed
        })
    ));
}

#[test]
fn progress_byte_cap_and_min_delta_coalesce_delivery_only() {
    let byte_capped_events = Arc::new(Mutex::new(Vec::new()));
    let byte_capped = RecordingObserver {
        events: Arc::clone(&byte_capped_events),
        decision: ProgressDecision::Continue,
    };
    let mut byte_capped_coordinator = operation(
        OperationControl::default()
            .with_progress_observer(byte_capped)
            .with_progress_limits(ProgressDeliveryLimits::new(usize::MAX, 0, 1)),
    );
    report(
        &mut byte_capped_coordinator,
        Phase::Parse,
        Unit::Records,
        7,
        None,
    )
    .expect("byte delivery cap does not reject semantic work");
    assert!(
        byte_capped_events
            .lock()
            .expect("recording lock")
            .is_empty()
    );
    assert!(matches!(
        report(
            &mut byte_capped_coordinator,
            Phase::Parse,
            Unit::Records,
            6,
            None
        ),
        Err(ControlCause::InvalidProgress {
            violation: ProgressViolation::CompletedRegressed
        })
    ));

    let coalesced_events = Arc::new(Mutex::new(Vec::new()));
    let coalesced = RecordingObserver {
        events: Arc::clone(&coalesced_events),
        decision: ProgressDecision::Continue,
    };
    let mut coalesced_coordinator = operation(
        OperationControl::default()
            .with_progress_observer(coalesced)
            .with_progress_limits(ProgressDeliveryLimits::new(usize::MAX, usize::MAX, 4)),
    );
    for completed in [1, 2, 4, 5, 8] {
        report(
            &mut coalesced_coordinator,
            Phase::Parse,
            Unit::Records,
            completed,
            Some(10),
        )
        .expect("coalesced progress remains valid");
    }
    assert_eq!(coalesced_events.lock().expect("recording lock").len(), 2);
    assert!(matches!(
        report(
            &mut coalesced_coordinator,
            Phase::Parse,
            Unit::Records,
            7,
            Some(10)
        ),
        Err(ControlCause::InvalidProgress {
            violation: ProgressViolation::CompletedRegressed
        })
    ));
}

#[test]
fn repeated_identical_final_progress_is_delivered_once() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let observer = RecordingObserver {
        events: Arc::clone(&events),
        decision: ProgressDecision::Continue,
    };
    let mut coordinator = operation(OperationControl::default().with_progress_observer(observer));

    report(&mut coordinator, Phase::Parse, Unit::Records, 10, Some(10))
        .expect("first final progress");
    report(&mut coordinator, Phase::Parse, Unit::Records, 10, Some(10))
        .expect("identical final progress is a semantic no-op");

    assert_eq!(events.lock().expect("recording lock").len(), 1);
}

#[test]
fn every_progress_regression_is_typed_and_latched() {
    let cases = [
        (
            (Phase::Parse, Unit::Records, 2, Some(4)),
            (Phase::Acquire, Unit::Bytes, 1, None),
            ProgressViolation::PhaseRegressed,
        ),
        (
            (Phase::Parse, Unit::Records, 2, Some(4)),
            (Phase::Parse, Unit::Records, 1, Some(4)),
            ProgressViolation::CompletedRegressed,
        ),
        (
            (Phase::Parse, Unit::Records, 2, Some(4)),
            (Phase::Parse, Unit::Records, 3, Some(3)),
            ProgressViolation::TotalRegressed,
        ),
        (
            (Phase::Parse, Unit::Records, 2, Some(4)),
            (Phase::Parse, Unit::Records, 3, None),
            ProgressViolation::TotalRegressed,
        ),
        (
            (Phase::Parse, Unit::Records, 2, Some(4)),
            (Phase::Parse, Unit::Records, 5, Some(4)),
            ProgressViolation::CompletedExceededTotal,
        ),
    ];

    for (initial, invalid, expected) in cases {
        let mut coordinator = operation(
            OperationControl::default()
                .with_progress_observer(|_: ProgressEvent<Phase, Unit>| ProgressDecision::Continue),
        );
        report(&mut coordinator, initial.0, initial.1, initial.2, initial.3)
            .expect("initial progress");
        let error = report(&mut coordinator, invalid.0, invalid.1, invalid.2, invalid.3)
            .expect_err("regression must fail");
        assert_eq!(
            error,
            ControlCause::InvalidProgress {
                violation: expected,
            }
        );
        assert_eq!(poll(&mut coordinator), Err(error.clone()));
    }
}

#[test]
fn progress_observer_can_run_a_nested_operation_without_internal_locks() {
    let nested_runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let nested_counter = Arc::clone(&nested_runs);
    let observer = move |_event: ProgressEvent<Phase, Unit>| {
        let mut nested = operation(OperationControl::default());
        poll(&mut nested).expect("nested operation is independent");
        nested_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        ProgressDecision::Continue
    };
    let mut outer = operation(OperationControl::default().with_progress_observer(observer));

    report(&mut outer, Phase::Acquire, Unit::Bytes, 1, Some(1))
        .expect("observer runs without coordinator or ledger locks");

    assert_eq!(nested_runs.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn observer_cancellation_and_panic_become_typed_latched_causes() {
    let observer = RecordingObserver {
        events: Arc::new(Mutex::new(Vec::new())),
        decision: ProgressDecision::Cancel,
    };
    let mut cancelled = operation(OperationControl::default().with_progress_observer(observer));
    assert_eq!(
        report(&mut cancelled, Phase::Acquire, Unit::Bytes, 1, None),
        Err(ControlCause::Cancelled {
            origin: CancellationOrigin::Observer,
        })
    );

    let mut panicked = operation(OperationControl::default().with_progress_observer(
        |_event: ProgressEvent<Phase, Unit>| -> ProgressDecision { panic!("observer panic") },
    ));
    let error = report(&mut panicked, Phase::Acquire, Unit::Bytes, 1, None)
        .expect_err("observer panic must be contained when unwind is available");
    assert_eq!(error, ControlCause::ObserverPanicked);
    assert_eq!(poll(&mut panicked), Err(ControlCause::ObserverPanicked));
}

#[test]
fn an_expired_deadline_is_a_typed_latched_cause() {
    let control = OperationControl::default().with_deadline(
        Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("past instant"),
    );
    let mut coordinator = operation(control);

    assert_eq!(
        report(
            &mut coordinator,
            Phase::Acquire,
            Unit::Bytes,
            u64::MAX,
            Some(0)
        ),
        Err(ControlCause::DeadlineExceeded)
    );
    assert_eq!(poll(&mut coordinator), Err(ControlCause::DeadlineExceeded));
}

#[test]
fn cancellation_signal_panic_becomes_a_typed_latched_cause() {
    let control = OperationControl::default().with_cancellation(PanickingCancellation);
    let mut coordinator = operation(control);

    assert_eq!(
        poll(&mut coordinator),
        Err(ControlCause::CancellationSignalPanicked)
    );
    assert_eq!(
        poll(&mut coordinator),
        Err(ControlCause::CancellationSignalPanicked)
    );
}

#[test]
fn opaque_panicking_drop_payloads_cannot_escape_control_boundaries() {
    let mut cancellation =
        operation(OperationControl::default().with_cancellation(PanickingDropCancellation));
    assert_eq!(
        poll(&mut cancellation),
        Err(ControlCause::CancellationSignalPanicked)
    );

    let mut observer =
        operation(OperationControl::default().with_progress_observer(PanickingDropObserver));
    assert_eq!(
        report(&mut observer, Phase::Acquire, Unit::Bytes, 1, None),
        Err(ControlCause::ObserverPanicked)
    );
}

#[test]
fn extension_destructor_panics_are_contained_when_control_is_dropped() {
    let control = OperationControl::<Phase, Unit>::default()
        .with_cancellation(DropOnlyCancellation)
        .with_progress_observer(DropOnlyObserver);
    drop(control);
}

struct CountingCancellation {
    token: CancellationToken,
    polls: Arc<AtomicUsize>,
}
impl baozi_operation::CancellationSignal for CountingCancellation {
    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::SeqCst);
        self.token.is_cancelled()
    }
}

#[test]
fn terminal_progress_delivers_and_observes_both_control_frontiers_without_evidence_headroom() {
    let evidence_limit = evidence_limit_for_progress_states(0);
    for mode in 0..3 {
        let polls = Arc::new(AtomicUsize::new(0));
        let events = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&events);
        let token = CancellationToken::new();
        let from_observer = token.clone();
        let control = OperationControl::default()
            .with_cancellation(CountingCancellation {
                token,
                polls: Arc::clone(&polls),
            })
            .with_progress_limits(ProgressDeliveryLimits::new(0, 0, u64::MAX).with_max_states(0))
            .with_progress_observer(move |event| {
                observed.lock().unwrap().push(event);
                if mode == 2 {
                    from_observer.cancel();
                }
                if mode == 1 {
                    ProgressDecision::Cancel
                } else {
                    ProgressDecision::Continue
                }
            });
        let finished = operation_with_evidence_limit(control, evidence_limit)
            .finish_without_output(None, final_progress())
            .unwrap();
        let expected = match mode {
            1 => Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Observer,
            }),
            2 => Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            }),
            _ => None,
        };
        assert_eq!(finished.control_cause, expected);
        assert_eq!(polls.load(Ordering::SeqCst), if mode == 1 { 1 } else { 2 });
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(
            (events[0].phase(), events[0].unit()),
            (Phase::Parse, Unit::Records)
        );
        assert_eq!(
            (
                events[0].completed(),
                events[0].total(),
                events[0].sequence()
            ),
            (10, Some(10), 0)
        );
    }
}

#[test]
fn terminal_progress_reuses_history_and_bypasses_transient_delivery_caps() {
    for final_unit in [Unit::Bytes, Unit::Records] {
        let events = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&events);
        let mut owner = operation(
            OperationControl::default()
                .with_progress_limits(
                    ProgressDeliveryLimits::new(1, usize::MAX, u64::MAX).with_max_states(1),
                )
                .with_progress_observer(move |event| {
                    observed.lock().unwrap().push(event);
                    ProgressDecision::Continue
                }),
        );
        report(&mut owner, Phase::Parse, Unit::Bytes, 1, Some(2)).unwrap();
        report(&mut owner, Phase::Parse, Unit::Bytes, 2, Some(2)).unwrap();
        let finished = owner
            .finish_without_output(None, FinalProgress::new(Phase::Parse, final_unit, 2))
            .unwrap();
        assert!(finished.control_cause.is_none());
        let events = events.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].completed(), events[0].sequence()), (1, 0));
        assert_eq!(
            (
                events[1].unit(),
                events[1].completed(),
                events[1].sequence()
            ),
            (final_unit, 2, 1)
        );
    }
}

#[test]
fn terminal_progress_checks_existing_history_before_delivery() {
    for (phase, total, violation) in [
        (Phase::Acquire, 6, ProgressViolation::PhaseRegressed),
        (Phase::Parse, 1, ProgressViolation::CompletedRegressed),
        (Phase::Parse, 4, ProgressViolation::TotalRegressed),
    ] {
        let events = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&events);
        let mut owner = operation(
            OperationControl::default().with_progress_observer(move |_| {
                observed.fetch_add(1, Ordering::SeqCst);
                ProgressDecision::Continue
            }),
        );
        report(&mut owner, Phase::Parse, Unit::Records, 2, Some(5)).unwrap();
        let finished = owner
            .finish_without_output(None, FinalProgress::new(phase, Unit::Records, total))
            .unwrap();
        assert_eq!(
            finished.control_cause,
            Some(ControlCause::InvalidProgress { violation })
        );
        assert_eq!(events.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn fifth_progress_state_requires_additional_evidence_headroom() {
    let evidence_limit = evidence_limit_for_progress_states(4);
    let events = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&events);
    let mut owner = operation_with_evidence_limit(
        OperationControl::default().with_progress_observer(move |_: ProgressEvent<Phase, Unit>| {
            observed.fetch_add(1, Ordering::SeqCst);
            ProgressDecision::Continue
        }),
        evidence_limit,
    );
    for (phase, unit) in PROGRESS_STATES[..4].iter().copied() {
        report(&mut owner, phase, unit, 1, None).expect("four progress states fit");
    }
    assert_eq!(events.load(Ordering::SeqCst), 4);
    let (phase, unit) = PROGRESS_STATES[4];
    let error = report(&mut owner, phase, unit, 1, None).unwrap_err();
    assert!(matches!(error, ControlCause::ProgressStorage {
        cause: ProgressStorageError::Evidence {
            cause: LedgerEvidenceError::LimitExceeded {
                purpose: LedgerEvidencePurpose::Progress, value, limit,
            },
        },
    } if value > limit && limit == evidence_limit));
    assert_eq!(poll(&mut owner), Err(error.clone()));
    assert_eq!(events.load(Ordering::SeqCst), 4);
    let finished = owner.finish_without_output(None, final_progress()).unwrap();
    assert_eq!(finished.control_cause, Some(error));
}
