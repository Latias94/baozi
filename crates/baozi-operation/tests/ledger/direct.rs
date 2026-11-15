use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct TrackedPayload {
    values: Vec<u8>,
    drops: Arc<AtomicUsize>,
}

impl Drop for TrackedPayload {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn tracked_storage(
    operation: &mut Direct,
    drops: &Arc<AtomicUsize>,
) -> RetainedStorage<TrackedPayload> {
    let plan = CapacityPlan::for_type::<u8>(0, 0, 7).unwrap();
    operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            let mut reservation = actions.reserve_retained(
                Dimension::OutputBytes as usize,
                plan.envelope_delta_bytes().unwrap(),
            )?;
            let mut values = Vec::new();
            values
                .try_reserve_exact(plan.allocator_additional())
                .unwrap();
            let actual = plan.finish(values.len(), values.capacity()).unwrap();
            actions.resize(&mut reservation, actual)?;
            values.resize(7, 42);
            Ok(reservation.bind_storage(TrackedPayload {
                values,
                drops: Arc::clone(drops),
            }))
        })
        .unwrap()
}

#[test]
fn no_output_completion_preserves_the_literal_work_prefix_without_commitments() {
    let mut operation = direct_operation(OperationControl::default());
    let initial = operation
        .with_action_execution::<_, StoreRuntimeError<Dimension>>(|actions| {
            actions.work_counters(Dimension::Records as usize)
        })
        .unwrap();
    assert_eq!(initial, (0, 0, 0));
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
        .resources
        .as_ref()
        .dimension(Dimension::Records as usize)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (2, 2));
}

#[test]
fn real_payload_and_snapshot_survive_either_drop_order() {
    for snapshot_first in [false, true] {
        let mut operation = direct_operation(OperationControl::default());
        let drops = Arc::new(AtomicUsize::new(0));
        let payload = tracked_storage(&mut operation, &drops);
        let retained = live_bytes(&mut operation, Dimension::OutputBytes);
        assert!(retained >= 7);
        let candidate = operation
            .with_output_execution::<_, StoreRuntimeError<Dimension>>(|execution| {
                Ok((execution.origin(), payload))
            })
            .unwrap();
        let finished = operation
            .finish_output(
                Some(candidate),
                None,
                FinalProgress::new(ObserverPhase::Publish, Unit::Work, 7),
                || Ok(7_u64),
            )
            .unwrap();
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        let (payload, generation) = finished.output.unwrap();
        let snapshot = finished.resources;
        assert_eq!(generation, 7);
        assert!(
            snapshot
                .as_ref()
                .dimension(Dimension::OutputBytes as usize)
                .unwrap()
                .peak_live_bytes()
                >= retained
        );
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        if snapshot_first {
            drop(snapshot);
            assert_eq!(drops.load(Ordering::SeqCst), 0);
            assert_eq!(payload.as_ref().values.as_slice(), &[42; 7]);
            drop(payload);
        } else {
            drop(payload);
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert!(snapshot.as_ref().peak_live_bytes() >= retained);
            drop(snapshot);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn real_payload_survives_operation_drop_and_cross_thread_transfer() {
    let mut operation = direct_operation(OperationControl::default());
    let drops = Arc::new(AtomicUsize::new(0));
    let payload = tracked_storage(&mut operation, &drops);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(ObserverPhase::Publish, Unit::Work, 7),
        )
        .unwrap();
    drop(finished);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    std::thread::spawn(move || {
        assert_eq!(payload.as_ref().values.as_slice(), &[42; 7]);
        drop(payload);
    })
    .join()
    .unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn real_payload_is_destroyed_once_during_unwind_with_its_snapshot() {
    let mut operation = direct_operation(OperationControl::default());
    let drops = Arc::new(AtomicUsize::new(0));
    let payload = tracked_storage(&mut operation, &drops);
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
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn denied_capacity_preserves_live_usage_and_the_terminal_failure() {
    let mut operation = direct_operation(OperationControl::default());
    let before = live_bytes(&mut operation, Dimension::OutputBytes);
    let result = operation.with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|context| {
        let result = context
            .services()
            .reserve_retained(Dimension::OutputBytes as usize, 129);
        assert_eq!(
            context
                .dimension_state(Dimension::OutputBytes as usize)?
                .live_bytes(),
            before
        );
        result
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
        .resources
        .as_ref()
        .dimension(Dimension::OutputBytes as usize)
        .unwrap();
    assert_eq!(output.peak_live_bytes(), 0);
}
