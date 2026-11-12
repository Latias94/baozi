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
    for role in 0..6 {
        let factory = test_factory();
        let keys = test_keys();
        let invalid = keys.unregistered_dimension;
        let mut policy = execution_policy(keys);
        let mut share = RetainedStoreSharePlan::new(keys.share_dimension, keys.share_dimension);
        match role {
            0 => policy.work_dimension = invalid,
            1 => policy.scratch_dimension = invalid,
            2 => policy.retained_dimension = invalid,
            3 => policy.semantic_bytes_dimension = Some(invalid),
            4 => share = RetainedStoreSharePlan::new(invalid, keys.share_dimension),
            5 => share = RetainedStoreSharePlan::new(keys.share_dimension, invalid),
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
        let result = TestOperation::try_new(
            control,
            direct_limits(8),
            test_account(&factory),
            share,
            policy,
        );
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
    let before_share = operation
        .raw
        .as_ref()
        .unwrap()
        .dimension(keys.share_dimension);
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
            .dimension(keys.share_dimension),
        before_share
    );
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    drop(result);
    drop(operation);
    assert_eq!(factory.snapshot().live_accounts(), 0);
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
