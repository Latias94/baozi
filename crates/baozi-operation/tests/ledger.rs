use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStorage, RetainedStoreSharePlan, StoreExecutionPolicy,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, CancellationToken, CapacityPlan, ControlCause,
    CounterClass, DimensionPolicy, FinalProgress, LedgerCause, LedgerEvidenceError,
    LedgerEvidencePurpose, LedgerLimits, LedgerLimitsError, OperationControl, OperationOwner,
    PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits, ProgressDecision, ProgressDeliveryLimits, ProgressEvent,
    ProgressObserver, ProgressPhase, ProgressUnit, StoreRuntimeError, StoreTerminalCause,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug)]
struct TestOwner;
impl OperationOwner for TestOwner {}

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
}

type Direct = DirectStoreOperation<TestOwner, ObserverPhase, Unit, Dimension>;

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
                    DimensionPolicy::reservable_bytes(0, 0, 16_384),
                ),
                (
                    Dimension::OutputBytes,
                    DimensionPolicy::reservable_bytes(0, 0, 128),
                ),
                (Dimension::Records, DimensionPolicy::counter(256, 256)),
            ]
            .into_iter(),
        )
        .unwrap(),
        account,
        RetainedStoreSharePlan::new(Dimension::Records as usize, Dimension::Records as usize),
        StoreExecutionPolicy {
            work_dimension: Dimension::Records as usize,
            scratch_dimension: Dimension::AssetBytes as usize,
            retained_dimension: Dimension::OutputBytes as usize,
            semantic_bytes_dimension: None,
        },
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
            let bytes = plan.envelope_delta_bytes().unwrap();
            let mut reservation = actions.reserve_retained(
                Dimension::OutputBytes as usize,
                bytes,
                u64::from(bytes != 0),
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

struct ReleasingCancellation {
    payload: Arc<Mutex<Option<RetainedStorage<Vec<u8>>>>>,
}
impl CancellationSignal for ReleasingCancellation {
    fn is_cancelled(&self) -> bool {
        drop(
            self.payload
                .lock()
                .expect("cancellation payload slot")
                .take(),
        );
        false
    }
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
