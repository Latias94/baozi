use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOwner, TestProgress, TestUnit, direct_operation, test_final_progress,
};
use crate::{OperationControl, StorePreparationFailureClass, StoreTerminalCause};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct CountPolls(Arc<AtomicUsize>);
impl crate::CancellationSignal for CountPolls {
    fn is_cancelled(&self) -> bool {
        self.0.fetch_add(1, Ordering::Relaxed);
        false
    }
}

fn with_actual_host<R>(
    action: impl FnOnce(
        &mut StoreActionExecution<'_, TestOwner, TestProgress, TestUnit, TestDimension>,
        usize,
        &Arc<AtomicUsize>,
    ) -> R,
) -> (R, StoreTerminalCause, (u64, u64), usize) {
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(CountPolls(Arc::clone(&polls))),
        32,
    );
    let mut result = None;
    let _ = operation.with_action_execution::<_, StoreRuntimeError<TestDimension>>(|host| {
        result = Some(action(host, keys.work_dimension, &polls));
        Ok(())
    });
    let after_close = polls.load(Ordering::Relaxed);
    let finished = operation
        .finish_without_output(None, test_final_progress())
        .unwrap();
    let counters = (
        finished.resources.attempted_work(),
        finished.resources.consumed_work(),
    );
    let cause = finished.terminal_cause;
    (
        result.expect("the action body ran"),
        cause,
        counters,
        after_close,
    )
}

#[test]
fn unmatched_begin_rejects_success_without_polling_or_inventing_consumption() {
    let (before_close, failure, counters, after_close) = with_actual_host(|host, key, polls| {
        host.begin_action(1).unwrap();
        assert_eq!(host.work_counters(key).unwrap(), (1, 0));
        let before_close = polls.load(Ordering::Relaxed);
        assert!(
            before_close != 0,
            "the fixture must instrument the actual poll owner"
        );
        assert_eq!(
            host.finish(true),
            Err(StoreRuntimeError::ObservedWorkIncomplete)
        );
        assert_eq!(polls.load(Ordering::Relaxed), before_close);
        before_close
    });
    assert_eq!(
        after_close, before_close,
        "unmatched-action Drop must not poll"
    );
    assert_eq!(counters, (1, 0));
    assert!(matches!(failure, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph
            && cause.code() == UNFINISHED_ACTION_CODE));
}

#[test]
fn tightening_counts_the_local_pending_action_and_completion_keeps_the_literal_prefix() {
    let (_, failure, counters, _) = with_actual_host(|host, key, _polls| {
        host.begin_action(118).unwrap();
        assert_eq!(host.action_pending, Some(118));
        assert_eq!(host.work_counters(key).unwrap(), (1, 0));
        let expected = StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: TestDimension::Work,
            class: crate::CounterClass::Consumed,
            value: 1,
            limit: 0,
        });
        assert_eq!(
            host.tighten_dimension_policy(key, DimensionPolicy::counter(32, 0)),
            Err(expected.clone())
        );
        assert_eq!(host.work_counters(key).unwrap(), (1, 0));
        assert_eq!(host.action_pending, Some(118));
        assert_eq!(host.complete_action(), Err(expected));
        assert!(host.action_pending.is_none());
        assert_eq!(host.work_counters(key).unwrap(), (1, 1));
        assert_eq!(host.context.parts.ordinary.debt.get(), 0);
    });
    assert_eq!(counters, (1, 1));
    assert!(matches!(failure, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Ledger));
}

#[test]
fn completed_events_reuse_the_host_and_keep_each_captured_control_cost() {
    let (_, failure, counters, _) = with_actual_host(|host, key, _polls| {
        for (index, cost) in [118, 35, 1].into_iter().enumerate() {
            host.begin_action(cost).unwrap();
            assert_eq!(host.action_pending, Some(cost));
            let completed = index as u64;
            assert_eq!(host.work_counters(key).unwrap(), (completed + 1, completed));
            host.complete_action().unwrap();
            assert!(host.action_pending.is_none());
            assert_eq!(
                host.work_counters(key).unwrap(),
                (completed + 1, completed + 1)
            );
        }
        assert_eq!(host.context.parts.ordinary.debt.get(), 154);
        host.finish(true).unwrap();
    });
    assert_eq!(counters, (3, 3));
    assert_eq!(failure, StoreTerminalCause::Success);
}

#[test]
fn action_callbacks_can_borrow_input_and_return_owned_values_without_a_send_bound() {
    let source = std::rc::Rc::new(vec![11_u32, 17, 23]);
    let (returned, cause, counters, _) = with_actual_host(|host, _key, _polls| {
        host.begin_action(1).unwrap();
        assert_eq!(source.as_slice(), &[11, 17, 23]);
        let returned = std::rc::Rc::clone(&source);
        host.complete_action().unwrap();
        returned
    });
    assert!(std::rc::Rc::ptr_eq(&source, &returned));
    assert_eq!(counters, (1, 1));
    assert_eq!(cause, StoreTerminalCause::Success);
}

#[test]
fn denied_admission_keeps_the_completed_prefix_without_capturing_another_action() {
    for class in [
        crate::CounterClass::Attempted,
        crate::CounterClass::Consumed,
    ] {
        let (before_close, failure, counters, after_close) =
            with_actual_host(|host, key, polls| {
                host.begin_action(118).unwrap();
                host.complete_action().unwrap();
                let attempted = if class == crate::CounterClass::Attempted {
                    1
                } else {
                    32
                };
                host.tighten_dimension_policy(key, DimensionPolicy::counter(attempted, 1))
                    .unwrap();
                let expected = StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                    dimension: TestDimension::Work,
                    class,
                    value: 2,
                    limit: 1,
                });
                assert_eq!(host.begin_action(35), Err(expected));
                assert!(host.action_pending.is_none());
                assert_eq!(host.work_counters(key).unwrap(), (2, 1));
                assert_eq!(host.context.parts.ordinary.debt.get(), 118);
                let before_close = polls.load(Ordering::Relaxed);
                host.finish(false).unwrap();
                assert_eq!(polls.load(Ordering::Relaxed), before_close);
                before_close
            });
        assert_eq!(after_close, before_close);
        assert_eq!(counters, (2, 1));
        assert!(matches!(failure, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Ledger));
    }
}

#[test]
fn a_second_begin_preserves_the_original_admission_and_latches_the_ignored_error() {
    let (before_close, failure, counters, after_close) = with_actual_host(|host, key, polls| {
        host.begin_action(118).unwrap();
        let before = polls.load(Ordering::Relaxed);
        assert_eq!(
            host.begin_action(35),
            Err(StoreRuntimeError::ObservedWorkOutstanding)
        );
        assert_eq!(host.action_pending, Some(118));
        assert_eq!(host.work_counters(key).unwrap(), (1, 0));
        host.complete_action().unwrap();
        assert_eq!(host.work_counters(key).unwrap(), (1, 1));
        assert_eq!(host.context.parts.ordinary.debt.get(), 118);
        assert_eq!(
            host.begin_action(1),
            Err(StoreRuntimeError::ExecutionStopped)
        );
        assert_eq!(host.finish(true), Err(StoreRuntimeError::ExecutionStopped));
        assert_eq!(polls.load(Ordering::Relaxed), before);
        before
    });
    assert_eq!(after_close, before_close);
    assert_eq!(counters, (1, 1));
    assert!(matches!(failure, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph
            && cause.code() == UNFINISHED_ACTION_CODE));
}

#[test]
fn completion_without_begin_latches_the_error_without_inventing_more_work() {
    for complete_first in [false, true] {
        let (before_close, failure, counters, after_close) =
            with_actual_host(|host, key, polls| {
                if complete_first {
                    host.begin_action(1).unwrap();
                    host.complete_action().unwrap();
                }
                let before = polls.load(Ordering::Relaxed);
                let completed = u64::from(complete_first);
                assert_eq!(
                    host.complete_action(),
                    Err(StoreRuntimeError::ObservedWorkIncomplete)
                );
                assert!(host.action_pending.is_none());
                assert_eq!(host.work_counters(key).unwrap(), (completed, completed));
                assert_eq!(
                    host.begin_action(1),
                    Err(StoreRuntimeError::ExecutionStopped)
                );
                assert_eq!(polls.load(Ordering::Relaxed), before);
                before
            });
        assert_eq!(after_close, before_close);
        let completed = u64::from(complete_first);
        assert_eq!(counters, (completed, completed));
        assert!(matches!(failure, StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
                && cause.code() == UNFINISHED_ACTION_CODE));
    }
}

#[test]
fn tightening_another_dimension_does_not_charge_it_for_the_local_pending_action() {
    let (_, failure, counters, _) = with_actual_host(|host, key, _polls| {
        host.begin_action(118).unwrap();
        host.tighten_dimension_policy(
            TestDimension::ScratchBytes as usize,
            DimensionPolicy::reservable_bytes(0, 0, 0),
        )
        .unwrap();
        assert_eq!(host.work_counters(key).unwrap(), (1, 0));
        host.complete_action().unwrap();
        assert_eq!(host.context.parts.ordinary.debt.get(), 118);
    });
    assert_eq!(counters, (1, 1));
    assert_eq!(failure, StoreTerminalCause::Success);
}

#[test]
fn progress_storage_and_policy_changes_preserve_the_pending_action_and_its_captured_cost() {
    let (_, failure, counters, _) = with_actual_host(|host, key, polls| {
        host.begin_action(118).unwrap();
        host.complete_action().unwrap();
        host.begin_action(35).unwrap();
        host.checkpoint().unwrap();
        let mut reservation = host
            .reserve_retained(TestDimension::ScratchBytes as usize, 16)
            .unwrap();
        host.resize(&mut reservation, 8).unwrap();
        host.tighten_dimension_policy(key, DimensionPolicy::counter(2, 2))
            .unwrap();
        assert_eq!(host.work_counters(key).unwrap(), (2, 1));
        let before_progress = polls.load(Ordering::Relaxed);
        host.context
            .report_progress(TestProgress::Build, TestUnit::Items, 1, Some(2))
            .unwrap();
        assert_eq!(polls.load(Ordering::Relaxed), before_progress + 1);
        reservation.release_storage(());
        assert_eq!(host.work_counters(key).unwrap(), (2, 1));
        assert_eq!(host.action_pending, Some(35));
        assert_eq!(host.context.parts.ordinary.debt.get(), 0);
        host.complete_action().unwrap();
        assert_eq!(host.work_counters(key).unwrap(), (2, 2));
        assert_eq!(host.context.parts.ordinary.debt.get(), 35);
    });
    assert_eq!(counters, (2, 2));
    assert_eq!(failure, StoreTerminalCause::Success);
}
