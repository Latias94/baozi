#![allow(
    clippy::result_large_err,
    reason = "the actual ledger and direct fixtures preserve allocation-free inline failures"
)]

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStorage, RetainedStoreSharePlan, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, CancellationToken, CapacityPlan, ControlCause,
    CounterClass, DimensionPolicy, FinalProgress, LedgerCause, LedgerEvidenceError,
    LedgerEvidencePurpose, LedgerLimits, LedgerLimitsError, LedgerSnapshot, LiveReservation,
    OperationControl, OperationCoordinator, OperationOwner, OperationPoll,
    PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits, ProgressDecision, ProgressDeliveryLimits, ProgressEvent,
    ProgressObserver, ProgressPhase, ProgressUnit, PublicationCause, StoreRuntimeError,
    StoreTerminalCause,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug)]
struct TestOwner;

impl OperationOwner for TestOwner {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Snapshot,
    Decode,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ObserverPhase {
    Work,
    Publish,
}

impl ProgressPhase for ObserverPhase {
    fn order(self) -> u32 {
        match self {
            Self::Work => 0,
            Self::Publish => 1,
        }
    }

    fn stable_id(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Publish => "publish",
        }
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
    AssetBytes,
    OutputBytes,
    Records,
    Unknown,
}

type Coordinator = OperationCoordinator<TestOwner, Phase, ObserverPhase, Unit, Dimension>;
type Reservation = LiveReservation<TestOwner, Phase, Dimension>;
type Direct = DirectStoreOperation<TestOwner, ObserverPhase, Unit, Phase, Dimension>;

const COMPLETE_PHASES: &[Phase] = &[Phase::Snapshot, Phase::Decode, Phase::Output];

fn coordinator_with(
    control: OperationControl<ObserverPhase, Unit>,
    limits: LedgerLimits<Dimension>,
) -> Coordinator {
    Coordinator::try_new(control, limits, COMPLETE_PHASES).expect("complete test phase catalog")
}

fn direct_owner(
    control: OperationControl<ObserverPhase, Unit>,
) -> (Direct, PhysicalStorageAccountFactory) {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let account = factory
        .try_create_account(PhysicalStorageAccountLimits::new(16_384, 32).unwrap())
        .unwrap();
    let operation = Direct::try_new(
        control,
        LedgerLimits::new(
            16_384,
            [
                (
                    Dimension::AssetBytes,
                    DimensionPolicy::reservable_bytes(0, 0, 0, 16_384),
                ),
                (
                    Dimension::OutputBytes,
                    DimensionPolicy::reservable_bytes(0, 0, 0, 128),
                ),
                (Dimension::Records, DimensionPolicy::counter(256, 256, 0)),
            ],
        )
        .unwrap(),
        COMPLETE_PHASES,
        account,
        RetainedStoreSharePlan::new(Dimension::Records, Dimension::Records),
        StoreExecutionPolicy {
            phase: Phase::Output,
            work_dimension: Dimension::Records,
            scratch_dimension: Dimension::AssetBytes,
            retained_dimension: Dimension::OutputBytes,
            semantic_bytes_dimension: None,
        },
        Phase::Snapshot,
    )
    .unwrap();
    (operation, factory)
}

fn direct_operation(control: OperationControl<ObserverPhase, Unit>) -> Direct {
    direct_owner(control).0
}

fn direct_progress(operation: &mut Direct, phase: ObserverPhase, completed: u64, total: u64) {
    operation
        .with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|context| {
            context.report_progress(phase, Unit::Work, completed, Some(total))
        })
        .unwrap();
}

fn direct_storage(operation: &mut Direct, length: usize) -> RetainedStorage<Vec<u8>> {
    let plan = CapacityPlan::for_type::<u8>(0, 0, length).unwrap();
    operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            let mut reservation = actions.reserve_retained(
                Phase::Output,
                Dimension::OutputBytes,
                plan.envelope_delta_bytes().unwrap(),
                1,
            )?;
            let mut values = Vec::new();
            values
                .try_reserve_exact(plan.allocator_additional())
                .unwrap();
            let actual = plan.finish(values.len(), values.capacity()).unwrap();
            actions.resize(&mut reservation, actual)?;
            values.resize(length, 42);
            reservation.bind_storage(values)
        })
        .unwrap()
}

trait SnapshotTestExt {
    fn ledger_snapshot(&mut self) -> LedgerSnapshot<Phase, Dimension>;
}

impl SnapshotTestExt for Coordinator {
    fn ledger_snapshot(&mut self) -> LedgerSnapshot<Phase, Dimension> {
        self.try_ledger_snapshot()
            .expect("test evidence snapshot must fit the configured bound")
    }
}

struct ReleasingCancellation {
    reservation: Arc<Mutex<Option<Reservation>>>,
}

impl CancellationSignal for ReleasingCancellation {
    fn is_cancelled(&self) -> bool {
        let reservation = self
            .reservation
            .lock()
            .expect("cancellation reservation lock")
            .take()
            .expect("cancellation reservation");
        drop(reservation);
        false
    }
}

fn limits(operation_live_bytes: u64) -> LedgerLimits<Dimension> {
    LedgerLimits::new(
        operation_live_bytes,
        [
            (
                Dimension::AssetBytes,
                DimensionPolicy::reservable_bytes(10, 8, 0, 20),
            ),
            (
                Dimension::OutputBytes,
                DimensionPolicy::reservable_bytes(64, 64, 16, 16),
            ),
            (Dimension::Records, DimensionPolicy::counter(32, 32, 8)),
        ],
    )
    .expect("valid frozen policy")
}

fn coordinator(operation_live_bytes: u64) -> Coordinator {
    coordinator_with(OperationControl::default(), limits(operation_live_bytes))
}

fn coordinator_with_tight_evidence_limit(
    mut build_limits: impl FnMut() -> LedgerLimits<Dimension>,
) -> Coordinator {
    let mut evidence_limit = 0;
    for _ in 0..16 {
        let limits = build_limits();
        evidence_limit = evidence_limit.max(limits.frozen_administrative_bytes());
        let limits = limits
            .try_with_evidence_byte_limit(evidence_limit)
            .expect("the frozen dimension evidence must fit its observed bound");
        match Coordinator::try_new(OperationControl::default(), limits, COMPLETE_PHASES) {
            Ok(mut coordinator) => {
                // This fixture exercises accounting after a real independently releasable
                // token exists. Its tight bound includes that token's actual Shared payload.
                let reservation =
                    coordinator
                        .checkpoint()
                        .reserve(Phase::Snapshot, Dimension::AssetBytes, 0);
                match reservation {
                    Ok(reservation) => {
                        drop(reservation);
                        return coordinator;
                    }
                    Err(LedgerCause::Evidence {
                        cause:
                            LedgerEvidenceError::LimitExceeded {
                                purpose: LedgerEvidencePurpose::SharedStorage,
                                value,
                                ..
                            },
                    }) => evidence_limit = value,
                    Err(cause) => panic!("unexpected tight Shared qualification failure: {cause}"),
                }
            }
            Err(LedgerCause::Evidence {
                cause:
                    LedgerEvidenceError::LimitExceeded {
                        purpose: LedgerEvidencePurpose::Phases,
                        value,
                        ..
                    },
            }) => evidence_limit = value,
            Err(cause) => panic!("unexpected tight evidence qualification failure: {cause}"),
        }
    }
    panic!("the tiny test catalog did not converge to its admitted evidence envelope")
}

fn run_with_timeout<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        let result = work();
        let _ = sender.send(result);
    });
    match receiver.recv_timeout(Duration::from_secs(2)) {
        Ok(result) => {
            worker.join().expect("operation worker");
            result
        }
        Err(error) => {
            drop(worker);
            panic!("operation callback blocked on an internal lock: {error}");
        }
    }
}

#[path = "ledger/accounting.rs"]
mod accounting;
#[path = "ledger/control.rs"]
mod control;
#[path = "ledger/direct.rs"]
mod direct;
#[path = "ledger/evidence.rs"]
mod evidence;
#[path = "ledger/reservation.rs"]
mod reservation;
