use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOwner, TestPhase, TestProgress, TestUnit, direct_operation, test_account,
    test_factory, test_final_progress,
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
        &mut StoreActionExecution<'_, TestOwner, TestProgress, TestUnit, TestPhase, TestDimension>,
        TestDimension,
        &Arc<AtomicUsize>,
    ) -> R,
) -> (R, StoreTerminalCause, (u64, u64), usize) {
    let factory = test_factory();
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(CountPolls(Arc::clone(&polls))),
        test_account(&factory),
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
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    let counters = (work.attempted(), work.consumed());
    let cause = finished.terminal_cause;
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
    (
        result.expect("the action body ran"),
        cause,
        counters,
        after_close,
    )
}

#[test]
fn a_physically_completed_unmatched_action_still_requires_ownership_resolution() {
    for physically_complete in [false, true] {
        let (before_close, failure, counters, after_close) =
            with_actual_host(|host, _key, polls| {
                host.begin_action(1).unwrap();
                if physically_complete {
                    // Owner-level fault injection: clients cannot extract or mutate this frame.
                    let frame = host.pending.as_mut().unwrap();
                    frame
                        .complete_batch_with_outcome(
                            &host.layout,
                            &mut host.context.parts.work.work,
                            [1],
                        )
                        .into_result()
                        .unwrap();
                }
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
            "unmatched-action Drop must not poll, including at zero remaining"
        );
        assert_eq!(counters, (1, u64::from(physically_complete)));
        assert!(matches!(failure, StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
                && cause.code() == ORDINARY_WORK_PERMIT_ABANDONED_CODE));
    }
}

#[test]
fn failed_completion_resolves_the_real_frame_before_returning_the_literal_prefix() {
    let (_, failure, counters, _) = with_actual_host(|host, key, _polls| {
        host.begin_action(118).unwrap();
        assert_eq!(host.action_pending, Some(118));
        let expected = StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: key,
            class: crate::CounterClass::Consumed,
            value: 1,
            limit: 0,
        });
        assert_eq!(
            host.tighten_dimension_policy(key, DimensionPolicy::counter(32, 0)),
            Err(expected.clone())
        );
        assert_eq!(host.complete_action(), Err(expected));
        assert!(host.pending.is_none());
        assert!(host.action_pending.is_none());
        host.context.parts.work.check_quiescent().unwrap();
    });
    assert_eq!(counters, (1, 1));
    assert!(matches!(failure, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Ledger));
}

#[test]
fn one_real_envelope_is_replenished_and_explicitly_closed_after_completed_leaves() {
    let (_, failure, counters, _) = with_actual_host(|host, _key, _polls| {
        for cost in [118, 35, 1] {
            host.begin_action(cost).unwrap();
            assert_eq!(host.action_pending, Some(cost));
            assert_eq!(host.pending.as_ref().unwrap().remaining, [1]);
            host.complete_action().unwrap();
            assert!(host.action_pending.is_none());
            assert_eq!(host.pending.as_ref().unwrap().remaining, [0]);
        }
        host.finish(true).unwrap();
        assert!(host.pending.is_none());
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
fn a_denied_refill_retains_the_idle_frame_without_capturing_another_action() {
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
                    dimension: key,
                    class,
                    value: 2,
                    limit: 1,
                });
                assert_eq!(host.begin_action(35), Err(expected));
                assert!(host.action_pending.is_none());
                assert_eq!(host.pending.as_ref().unwrap().remaining, [0]);
                assert_eq!(host.work_counters(key).unwrap(), (2, 1, 0));
                let before_close = polls.load(Ordering::Relaxed);
                host.finish(false).unwrap();
                assert!(host.pending.is_none());
                host.context.parts.work.check_quiescent().unwrap();
                assert_eq!(polls.load(Ordering::Relaxed), before_close);
                before_close
            });
        assert_eq!(after_close, before_close);
        assert_eq!(counters, (2, 1));
        assert!(matches!(failure, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Ledger));
    }
}
