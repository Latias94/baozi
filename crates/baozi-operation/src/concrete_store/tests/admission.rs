use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Polls(Arc<AtomicUsize>);

impl crate::CancellationSignal for Polls {
    fn is_cancelled(&self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        false
    }
}

#[test]
fn startup_rejects_invalid_positions_without_running_control_callbacks() {
    for role in 0..4 {
        let factory = test_factory();
        let keys = test_keys();
        let invalid = keys.unregistered_dimension;
        let mut policy = execution_policy(keys);
        match role {
            0 => policy.work_dimension = invalid,
            1 => policy.scratch_dimension = invalid,
            2 => policy.retained_dimension = invalid,
            3 => policy.semantic_bytes_dimension = Some(invalid),
            _ => unreachable!(),
        }
        let polls = Arc::new(AtomicUsize::new(0));
        let events = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&events);
        let control = OperationControl::default()
            .with_cancellation(Polls(Arc::clone(&polls)))
            .with_progress_observer(move |_| {
                observed.fetch_add(1, Ordering::SeqCst);
                crate::ProgressDecision::Continue
            });
        let result =
            TestOperation::try_new(control, direct_limits(8), test_account(&factory), policy);
        assert_eq!(
            result.err(),
            Some(StoreRuntimeError::Ledger(LedgerCause::UnknownPosition {
                position: invalid
            }))
        );
        assert_eq!(polls.load(Ordering::SeqCst), 0);
        assert_eq!(events.load(Ordering::SeqCst), 0);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn initial_storage_rejects_invalid_positions_before_work_or_physical_admission() {
    let factory = test_factory();
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(Polls(Arc::clone(&polls))),
        test_account(&factory),
        8,
    );
    let before_account = operation.account().snapshot();
    let before_work = operation
        .raw
        .as_ref()
        .unwrap()
        .dimension(keys.work_dimension);
    let result = operation.reserve_initial_storage(keys.unregistered_dimension, 8, 1);
    assert_eq!(
        result.as_ref().err(),
        Some(&StoreRuntimeError::Ledger(LedgerCause::UnknownPosition {
            position: keys.unregistered_dimension,
        }))
    );
    assert_eq!(operation.account().snapshot(), before_account);
    assert_eq!(
        operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.work_dimension),
        before_work
    );
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    drop(result);
    drop(operation);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn unused_physical_reservations_roll_back_on_drop_and_unwind() {
    for unwind in [false, true] {
        let factory = test_factory();
        let (mut operation, keys) =
            direct_operation(OperationControl::default(), test_account(&factory), 8);
        let before = operation.account().snapshot();
        let reservation = operation
            .reserve_initial_storage(keys.retained_dimension, 8, 1)
            .unwrap();
        let admitted = operation.account().snapshot();
        assert_eq!(
            admitted.live_retained_bytes(),
            before.live_retained_bytes() + 8
        );
        assert_eq!(
            admitted.live_retained_allocations(),
            before.live_retained_allocations() + 1
        );
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _unused = reservation;
            if unwind {
                panic!("the host unwinds before constructing its local payload");
            }
        }));
        assert_eq!(result.is_err(), unwind);
        let after = operation.account().snapshot();
        assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            before.live_retained_allocations()
        );
        assert_eq!(
            operation
                .raw
                .as_ref()
                .unwrap()
                .dimension(keys.retained_dimension)
                .unwrap()
                .current_live_bytes(),
            0
        );
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        assert!(finished.output.is_none());
        assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
        assert_eq!(finished.snapshot.as_ref().active_reservations(), 0);
        drop(finished);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn service_admission_validates_positions_before_polling_or_attempted_work() {
    let factory = test_factory();
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(Polls(Arc::clone(&polls))),
        test_account(&factory),
        8,
    );
    let before = operation.account().snapshot();
    assert_eq!(
        operation.admit_service_work([keys.work_dimension, usize::MAX], [1, 1]),
        Err(StoreRuntimeError::Ledger(LedgerCause::UnknownPosition {
            position: usize::MAX
        }))
    );
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    assert_eq!(operation.account().snapshot(), before);
    let work = operation
        .raw
        .as_ref()
        .unwrap()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (0, 0));
    drop(operation);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
