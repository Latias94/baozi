#![allow(
    clippy::result_large_err,
    reason = "tests retain the exact inline callback and accounting errors"
)]

use std::convert::Infallible;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, CounterClass, LedgerCause,
    StorePreparationFailureClass, StoreTerminalCause,
};

use super::*;
use crate::{PostProcessControl, PostProcessResourceEvidence, test_fixtures};

struct CountPolls {
    polls: Arc<AtomicUsize>,
    cancel_at: Arc<AtomicUsize>,
}

impl CancellationSignal for CountPolls {
    fn is_cancelled(&self) -> bool {
        let poll = self.polls.fetch_add(1, Ordering::Relaxed) + 1;
        poll >= self.cancel_at.load(Ordering::Relaxed)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum TestError {
    Callback(&'static str),
    Runtime(StoreRuntimeError<PostProcessDimension>),
}

impl From<StoreRuntimeError<PostProcessDimension>> for TestError {
    fn from(cause: StoreRuntimeError<PostProcessDimension>) -> Self {
        Self::Runtime(cause)
    }
}

fn with_operation<T>(
    polls: &Arc<AtomicUsize>,
    body: impl FnOnce(&mut DirectEditTransaction<'_>, u64) -> T,
) -> (
    SceneEditDirectCompletion<PostProcessDimension, Infallible>,
    T,
) {
    with_operation_and_cancel_at(polls, &Arc::new(AtomicUsize::new(usize::MAX)), body)
}

fn with_operation_and_cancel_at<T>(
    polls: &Arc<AtomicUsize>,
    cancel_at: &Arc<AtomicUsize>,
    body: impl FnOnce(&mut DirectEditTransaction<'_>, u64) -> T,
) -> (
    SceneEditDirectCompletion<PostProcessDimension, Infallible>,
    T,
) {
    let mut scene = test_fixtures::canonical_triangle_scene();
    let control = PostProcessControl::default().with_cancellation_signal(CountPolls {
        polls: Arc::clone(polls),
        cancel_at: Arc::clone(cancel_at),
    });
    with_test_operation(&mut scene, control, move |operation| {
        let (attempted, completed) = operation
            .with_action_execution(|_, active| {
                active.work_counters(PostProcessDimension::Work as usize)
            })
            .unwrap();
        assert_eq!((attempted, completed), (0, 0));
        body(operation, completed)
    })
}

fn assert_failed_prefix(
    operation: SceneEditDirectCompletion<PostProcessDimension, Infallible>,
    class: StorePreparationFailureClass,
    attempted: u64,
    consumed: u64,
) {
    assert!(operation.evidence.is_none());
    let StoreTerminalCause::Failure(cause) = operation.terminal_cause else {
        panic!("the terminal owner must retain its failure");
    };
    assert_eq!(cause.class(), class);
    if class == StorePreparationFailureClass::Control {
        assert_eq!(
            operation.control_cause,
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            })
        );
    }
    assert_eq!(
        (
            operation.resources.attempted_work(),
            operation.resources.consumed_work(),
        ),
        (attempted, consumed)
    );
}

#[test]
fn pending_callback_error_survives_cleanup_with_its_completed_prefix() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = [0; 2];
        let mut polls_at_exit = 0;
        let result = operation.with_action_execution(|_, active| {
            run_unit(active, || physical[0] = 1)?;
            active.begin_action(1)?;
            physical[1] = 2;
            polls_at_exit = polls.load(Ordering::Relaxed);
            Err::<(), _>(TestError::Callback("callback rejected the leaf"))
        });
        assert_eq!(
            result,
            Err(TestError::Callback("callback rejected the leaf"))
        );
        assert_eq!(physical, [1, 2]);
        assert_eq!(
            polls.load(Ordering::Relaxed),
            polls_at_exit,
            "cleanup must not poll"
        );
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::ProductGraph,
        initial + 2,
        initial + 1,
    );
}

#[test]
fn actual_leaf_unwind_releases_pending_without_completing_or_polling() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = [0; 2];
        let mut polls_at_exit = 0;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation.with_action_execution(|_, active| {
                run_unit(active, || physical[0] = 1)?;
                run_unit(active, || -> () {
                    physical[1] = 2;
                    polls_at_exit = polls.load(Ordering::Relaxed);
                    std::panic::panic_any("injected physical leaf panic");
                })
            })
        }));
        let payload = result.expect_err("the physical leaf must unwind through the adapter");
        assert_eq!(
            payload.downcast_ref::<&str>(),
            Some(&"injected physical leaf panic")
        );
        assert_eq!(physical, [1, 2]);
        assert_eq!(
            polls.load(Ordering::Relaxed),
            polls_at_exit,
            "unwind must not poll"
        );
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::ProductGraph,
        initial + 2,
        initial + 1,
    );
}

#[test]
fn successful_return_with_pending_ownership_is_a_sticky_contract_failure() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let physical = 0;
        let mut polls_at_exit = 0;
        let result = operation.with_action_execution(|_, active| {
            active.begin_action(1)?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial)
            );
            polls_at_exit = polls.load(Ordering::Relaxed);
            Ok::<_, StoreRuntimeError<PostProcessDimension>>(())
        });
        assert_eq!(result, Err(StoreRuntimeError::ObservedWorkIncomplete));
        assert_eq!(physical, 0);
        assert_eq!(
            polls.load(Ordering::Relaxed),
            polls_at_exit,
            "contract cleanup must not poll"
        );
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::ProductGraph,
        initial + 1,
        initial,
    );
}

#[test]
fn failed_completion_keeps_the_actual_write_and_original_ledger_cause() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = 0;
        let mut polls_at_exit = 0;
        let expected = StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: PostProcessDimension::Work,
            class: CounterClass::Consumed,
            value: initial + 1,
            limit: initial,
        });
        let result = operation.with_action_execution(|_, active| {
            active.begin_action(118)?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial)
            );
            physical = 1;
            // A policy tightened after admission rejects the physical completion, not its prefix.
            let tightened = active.tighten_dimension_policy(
                PostProcessDimension::Work as usize,
                DimensionPolicy::counter(MAX_WORK, initial),
            );
            assert_eq!(tightened, Err(expected.clone()));
            let completed = active.complete_action();
            assert_eq!(completed, Err(expected.clone()));
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial + 1)
            );
            polls_at_exit = polls.load(Ordering::Relaxed);
            completed
        });
        assert_eq!(result, Err(expected));
        assert_eq!(physical, 1);
        assert_eq!(
            polls.load(Ordering::Relaxed),
            polls_at_exit,
            "failed completion must not poll"
        );
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::Ledger,
        initial + 1,
        initial + 1,
    );
}

#[test]
fn idle_success_and_known_errors_keep_completed_work_after_owner_exit() {
    for (known_error, requested) in [(false, None), (true, Some(41)), (true, None)] {
        let polls = Arc::new(AtomicUsize::new(0));
        let resources = {
            let mut scene = test_fixtures::canonical_triangle_scene();
            let control = PostProcessControl::default().with_cancellation_signal(CountPolls {
                polls: Arc::clone(&polls),
                cancel_at: Arc::new(AtomicUsize::new(usize::MAX)),
            });
            let plan = plan_selected_runtime(crate::PostProcessBudgets::default()).unwrap();
            let generation = scene.generation();
            let mut operation = plan.start(&mut scene, control.into_runtime()).unwrap();
            let (attempted, initial) = operation
                .with_action_execution(|_, active| {
                    active.work_counters(PostProcessDimension::Work as usize)
                })
                .unwrap();
            assert_eq!((attempted, initial), (0, 0));
            let mut physical = [0; 3];
            let mut polls_at_exit = 0;
            let result = operation.with_action_execution(|_, active| {
                assert_eq!(
                    active
                        .work_counters(PostProcessDimension::Work as usize)
                        .unwrap(),
                    (initial, initial)
                );
                for (index, destination) in physical.iter_mut().enumerate() {
                    run_unit(active, || *destination = index + 1)?;
                    let completed = initial + index as u64 + 1;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (completed, completed)
                    );
                }
                polls_at_exit = polls.load(Ordering::Relaxed);
                if known_error {
                    Err(TestError::Callback("known idle error"))
                } else {
                    Ok(())
                }
            });
            assert_eq!(physical, [1, 2, 3]);
            if known_error {
                assert_eq!(result, Err(TestError::Callback("known idle error")));
            } else {
                assert_eq!(result, Ok(()));
            }
            assert_eq!(
                polls.load(Ordering::Relaxed),
                polls_at_exit + usize::from(!known_error)
            );
            let finished = operation
                .finish_without_output(requested, final_progress())
                .unwrap();
            assert!(finished.evidence.is_none());
            assert_eq!(finished.control_cause, None);
            if known_error {
                let StoreTerminalCause::Failure(cause) = finished.terminal_cause else {
                    panic!("a known callback error cannot become success");
                };
                if let Some(code) = requested {
                    assert_eq!(cause.class(), StorePreparationFailureClass::Requested);
                    assert_eq!(cause.code(), code);
                } else {
                    assert_eq!(cause.class(), StorePreparationFailureClass::ProductGraph);
                }
            } else {
                assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
            }
            assert_eq!(
                (
                    finished.resources.attempted_work(),
                    finished.resources.consumed_work(),
                ),
                (initial + 3, initial + 3)
            );
            let resources =
                PostProcessResourceEvidence::from_usage(finished.resources, finished.control_cause);
            assert_eq!(resources.peak_live_bytes(), 0);
            assert_eq!(resources.peak_staging_bytes(), 0);
            assert_eq!(resources.attempted_work_actions(), initial + 3);
            assert_eq!(resources.consumed_work_actions(), initial + 3);
            assert_eq!(resources.terminal_control_cause(), None);
            assert_eq!(
                resources.work_action_contract(),
                "typed-scene-preparation-actions/v1"
            );
            assert_eq!(scene.generation(), generation);
            resources
        };
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
    }
}

#[test]
fn panic_between_completed_leaves_keeps_abandonment_without_polling() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = 0;
        let mut polls_at_exit = 0;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation.with_action_execution(
                |_, active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
                    run_unit(active, || physical = 1)?;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (initial + 1, initial + 1)
                    );
                    polls_at_exit = polls.load(Ordering::Relaxed);
                    std::panic::panic_any("injected idle region panic");
                },
            )
        }));
        let payload =
            result.expect_err("idle region unwind must not become a verified error return");
        assert_eq!(
            payload.downcast_ref::<&str>(),
            Some(&"injected idle region panic")
        );
        assert_eq!(physical, 1);
        assert_eq!(polls.load(Ordering::Relaxed), polls_at_exit);
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::ProductGraph,
        initial + 1,
        initial + 1,
    );
}

#[test]
fn callback_capture_drop_unwinds_through_idle_sequence_without_polling() {
    struct CaptureDrop(Arc<AtomicUsize>);
    impl Drop for CaptureDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
            std::panic::panic_any("callback capture drop");
        }
    }

    let polls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = 0;
        let mut polls_at_exit = 0;
        let captured = CaptureDrop(Arc::clone(&drops));
        let destination = &mut physical;
        let observed_polls = &mut polls_at_exit;
        let counter = Arc::clone(&polls);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation.with_action_execution(
                move |_, active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
                    run_unit(active, || *destination = 1)?;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (initial + 1, initial + 1)
                    );
                    *observed_polls = counter.load(Ordering::Relaxed);
                    std::hint::black_box(&captured);
                    Ok(())
                },
            )
        }));
        let payload = result.expect_err("the owned callback capture must unwind at return");
        assert_eq!(
            payload.downcast_ref::<&str>(),
            Some(&"callback capture drop")
        );
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(physical, 1);
        assert_eq!(polls.load(Ordering::Relaxed), polls_at_exit);
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::ProductGraph,
        initial + 1,
        initial + 1,
    );
}

#[test]
fn completed_leaf_value_drop_unwinds_through_idle_sequence_without_polling() {
    struct ReturnedDrop(Arc<AtomicUsize>);
    impl Drop for ReturnedDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
            std::panic::panic_any("completed leaf value drop");
        }
    }

    let polls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = 0;
        let mut polls_at_exit = 0;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation.with_action_execution(
                |_, active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
                    let returned = run_unit(active, || {
                        physical = 1;
                        ReturnedDrop(Arc::clone(&drops))
                    })?;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (initial + 1, initial + 1)
                    );
                    polls_at_exit = polls.load(Ordering::Relaxed);
                    std::hint::black_box(&returned);
                    Ok(())
                },
            )
        }));
        let payload =
            result.expect_err("a completed leaf value must unwind during normal destruction");
        assert_eq!(
            payload.downcast_ref::<&str>(),
            Some(&"completed leaf value drop")
        );
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(physical, 1);
        assert_eq!(polls.load(Ordering::Relaxed), polls_at_exit);
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::ProductGraph,
        initial + 1,
        initial + 1,
    );
}

#[test]
fn runtime_refill_denial_keeps_the_literal_write_prefix_and_original_ledger_cause() {
    for class in [CounterClass::Attempted, CounterClass::Consumed] {
        let polls = Arc::new(AtomicUsize::new(0));
        let (operation, initial) = with_operation(&polls, |operation, initial| {
            let mut physical = [0; 2];
            let mut polls_at_exit = 0;
            let expected = StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                dimension: PostProcessDimension::Work,
                class,
                value: initial + 2,
                limit: initial + 1,
            });
            let result = operation.with_action_execution(|_, active| {
                run_unit(active, || physical[0] = 1)?;
                let attempted = if class == CounterClass::Attempted {
                    initial + 1
                } else {
                    MAX_WORK
                };
                active.tighten_dimension_policy(
                    PostProcessDimension::Work as usize,
                    DimensionPolicy::counter(attempted, initial + 1),
                )?;
                let denied = active.begin_action(1);
                if denied.is_ok() {
                    physical[1] = 1;
                }
                assert_eq!(denied, Err(expected.clone()));
                assert_eq!(
                    active
                        .work_counters(PostProcessDimension::Work as usize)
                        .unwrap(),
                    (initial + 2, initial + 1)
                );
                polls_at_exit = polls.load(Ordering::Relaxed);
                denied
            });
            assert_eq!(result, Err(expected));
            assert_eq!(physical, [1, 0]);
            assert_eq!(polls.load(Ordering::Relaxed), polls_at_exit);
            initial
        });
        assert_failed_prefix(
            operation,
            StorePreparationFailureClass::Ledger,
            initial + 2,
            initial + 1,
        );
    }
}

#[test]
fn scratch_allocation_between_leaves_reuses_the_same_invocation_budget_after_drop() {
    let polls = Arc::new(AtomicUsize::new(0));
    let mut scene = test_fixtures::canonical_triangle_scene();
    let scratch_limit = test_startup_scratch_bytes(&mut scene)
        + CapacityPlan::for_type::<u8>(0, 0, 3)
            .unwrap()
            .envelope_delta_bytes()
            .unwrap();
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = [0; 2];
        operation
            .with_action_execution(
                |_, active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
                    active.tighten_dimension_policy(
                        PostProcessDimension::ScratchBytes as usize,
                        DimensionPolicy::reservable_bytes(0, 0, scratch_limit),
                    )?;
                    run_unit(active, || physical[0] = 1)?;
                    let mut scratch = ScratchVec::<u8>::new(active, 3)?;
                    run_unit(active, || {
                        scratch.values_mut().extend_from_slice(&[4, 5, 6])
                    })?;
                    assert_eq!(scratch.values().as_slice(), [4, 5, 6]);
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (initial + 2, initial + 2)
                    );
                    drop(scratch);
                    let reused = ScratchVec::<u8>::new(active, 3)?;
                    assert!(reused.values().is_empty());
                    drop(reused);
                    run_unit(active, || physical[1] = 2)?;
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(physical, [1, 2]);
        initial
    });
    assert!(operation.evidence.is_none());
    assert_eq!(operation.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(operation.control_cause, None);
    let resources =
        PostProcessResourceEvidence::from_usage(operation.resources, operation.control_cause);
    assert_eq!(resources.peak_staging_bytes(), scratch_limit);
    assert_eq!(resources.peak_live_bytes(), scratch_limit);
    assert_eq!(
        (
            resources.attempted_work_actions(),
            resources.consumed_work_actions(),
        ),
        (initial + 3, initial + 3)
    );
}

#[test]
fn work_rejection_after_scratch_allocation_releases_storage_without_completing_future_work() {
    struct ScratchValue(Arc<AtomicUsize>);

    impl Drop for ScratchValue {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let polls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = 0;
        let mut polls_at_exit = 0;
        let result = operation.with_action_execution(|_, active| {
            run_unit(active, || physical = 1)?;
            active.tighten_dimension_policy(
                PostProcessDimension::Work as usize,
                DimensionPolicy::counter(MAX_WORK, initial + 1),
            )?;
            let mut scratch = ScratchVec::<ScratchValue>::new(active, 1)?;
            scratch.values_mut().push(ScratchValue(Arc::clone(&drops)));
            let result = run_unit(active, || physical = 2);
            polls_at_exit = polls.load(Ordering::Relaxed);
            drop(scratch);
            result
        });
        assert!(matches!(
            result,
            Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                class: CounterClass::Consumed,
                dimension,
                value,
                limit,
            })) if dimension == PostProcessDimension::Work && value == initial + 2 && limit == initial + 1
        ));
        assert_eq!(physical, 1);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(polls.load(Ordering::Relaxed), polls_at_exit);
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::Ledger,
        initial + 2,
        initial + 1,
    );
    assert_eq!(drops.load(Ordering::Relaxed), 1);
}

#[test]
fn final_cancellation_closes_idle_sequences_and_preserves_short_and_full_prefixes() {
    for actions in [0, 1, 31, 32, 33, 255, 256, 257] {
        for inside_checkpoint in [false, true] {
            let polls = Arc::new(AtomicUsize::new(0));
            let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
            let (operation, initial) =
                with_operation_and_cancel_at(&polls, &cancel_at, |operation, initial| {
                    let mut physical = [0_u8; 257];
                    let mut polls_at_exit = 0;
                    let result = operation.with_action_execution(|_, active| {
                        for destination in physical.iter_mut().take(actions) {
                            run_unit(active, || *destination = 1)?;
                        }
                        let completed = initial + actions as u64;
                        assert_eq!(
                            active
                                .work_counters(PostProcessDimension::Work as usize)
                                .unwrap(),
                            (completed, completed)
                        );
                        polls_at_exit = polls.load(Ordering::Relaxed);
                        cancel_at.store(polls_at_exit + 1, Ordering::Relaxed);
                        if inside_checkpoint {
                            active.checkpoint()?;
                        }
                        Ok::<(), StoreRuntimeError<PostProcessDimension>>(())
                    });
                    assert_eq!(
                        result,
                        Err(StoreRuntimeError::Control(ControlCause::Cancelled {
                            origin: CancellationOrigin::Signal,
                        }))
                    );
                    assert!(physical[..actions].iter().all(|value| *value == 1));
                    assert!(physical[actions..].iter().all(|value| *value == 0));
                    assert_eq!(polls.load(Ordering::Relaxed), polls_at_exit + 1);
                    initial
                });
            assert_failed_prefix(
                operation,
                StorePreparationFailureClass::Control,
                initial + actions as u64,
                initial + actions as u64,
            );
        }
    }
}

#[test]
fn weighted_begin_counts_one_action_and_denied_refill_keeps_prefix() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = [0; 2];
        let result = operation.with_action_execution(|_, active| {
            active.begin_action(118)?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial)
            );
            physical[0] = 1;
            active.complete_action()?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial + 1)
            );
            active.tighten_dimension_policy(
                PostProcessDimension::Work as usize,
                DimensionPolicy::counter(initial + 1, initial + 1),
            )?;
            let denied = active.begin_action(35);
            if denied.is_ok() {
                physical[1] = 1;
            }
            assert!(matches!(denied, Err(StoreRuntimeError::Ledger(_))));
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 2, initial + 1)
            );
            denied
        });
        assert!(matches!(result, Err(StoreRuntimeError::Ledger(_))));
        assert_eq!(physical, [1, 0]);
        initial
    });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::Ledger,
        initial + 2,
        initial + 1,
    );
}

#[test]
fn weighted_next_action_polls_before_reading_and_idle_error_cleanup_adds_no_poll() {
    let polls = Arc::new(AtomicUsize::new(0));
    let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
    let (operation, initial) =
        with_operation_and_cancel_at(&polls, &cancel_at, |operation, initial| {
            let mut physical = [0; 3];
            let mut before = 0;
            let result = operation.with_action_execution(|_, active| {
                for destination in physical.iter_mut().take(2) {
                    active.begin_action(118)?;
                    *destination = 1;
                    active.complete_action()?;
                }
                before = polls.load(Ordering::Relaxed);
                cancel_at.store(before + 1, Ordering::Relaxed);
                active.begin_action(35)?;
                physical[2] = 1;
                active.complete_action()
            });
            assert_eq!(
                result,
                Err(StoreRuntimeError::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal
                }))
            );
            assert_eq!(physical, [1, 1, 0]);
            assert_eq!(polls.load(Ordering::Relaxed), before + 1);
            initial
        });
    assert_failed_prefix(
        operation,
        StorePreparationFailureClass::Control,
        initial + 2,
        initial + 2,
    );
}

#[test]
fn selection_scratch_observes_entry_reservation_and_exit_control_before_returning_ownership() {
    use baozi_core::__scene_integration::integration::{
        SceneGeometryPlanStorage, SceneGeometryReplacement,
    };

    // Entry and exit remain observable for inline rows. A second row also admits heap backing.
    for (count, cancel_poll, expected_polls) in [
        (0, usize::MAX, 2),
        (0, 1, 1),
        (usize::MAX, 1, 1),
        (0, 2, 2),
        (1, 2, 2),
        (2, 2, 2),
        (2, 3, 3),
        (2, usize::MAX, 3),
    ] {
        let mut scene = test_fixtures::canonical_triangle_scene();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let plan = plan_selected_runtime(crate::PostProcessBudgets::default()).unwrap();
        let polls = Arc::new(AtomicUsize::new(0));
        let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
        let control = crate::PostProcessControl::default().with_cancellation_signal(CountPolls {
            polls: Arc::clone(&polls),
            cancel_at: Arc::clone(&cancel_at),
        });
        let mut operation = plan.start(&mut scene, control.into_runtime()).unwrap();
        polls.store(0, Ordering::Relaxed);
        cancel_at.store(cancel_poll, Ordering::Relaxed);
        let entered = std::cell::Cell::new(false);
        let result = operation.with_action_execution(|_, runtime| {
            entered.set(true);
            let mut replacements = (0..count).map(|_| SceneGeometryReplacement::new(target));
            SceneGeometryPlanStorage::try_collect(runtime, |_| {
                Ok::<_, StoreRuntimeError<_>>(replacements.next())
            })
        });
        match result {
            Err(StoreRuntimeError::Control(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            })) if cancel_poll != usize::MAX => {
                assert_eq!(entered.get(), cancel_poll != 1);
            }
            Ok(owner) if cancel_poll == usize::MAX => {
                assert!(entered.get());
                drop(owner);
            }
            _ => panic!("the actual selection boundary must retain control precedence"),
        }
        assert_eq!(polls.load(Ordering::Relaxed), expected_polls);
        let finished = operation
            .finish_without_output(None, final_progress())
            .unwrap();
        assert!(finished.evidence.is_none());
        if cancel_poll == usize::MAX {
            assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
            assert_eq!(finished.control_cause, None);
        } else {
            assert!(
                matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Control)
            );
            assert_eq!(
                finished.control_cause,
                Some(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal
                })
            );
        }
    }
}

fn zero_live_storage_plan() -> RuntimePlan {
    RuntimePlan {
        limits: LedgerLimits::with_evidence_byte_limit(
            0,
            MAX_BYTES,
            [
                PostProcessDimension::Work,
                PostProcessDimension::ScratchBytes,
                PostProcessDimension::SceneOutput,
                PostProcessDimension::OutcomeEvidence,
            ]
            .into_iter()
            .map(|dimension| {
                let policy = if dimension == PostProcessDimension::Work {
                    DimensionPolicy::counter(MAX_WORK, MAX_WORK)
                } else {
                    DimensionPolicy::reservable_bytes(0, 0, MAX_BYTES)
                };
                (dimension, policy)
            }),
        )
        .unwrap(),
    }
}

#[test]
fn empty_usage_completion_accepts_zero_live_storage_budget() {
    let (mut scene, import) = test_fixtures::canonical_triangle_import().into_parts();
    let generation = scene.generation();
    let operation = zero_live_storage_plan()
        .start(&mut scene, PostProcessControl::default().into_runtime())
        .expect("empty usage startup has no live storage to admit");
    let finished = operation
        .finish_without_output(None, final_progress())
        .unwrap();
    assert!(finished.evidence.is_none());
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.control_cause, None);
    assert_eq!(scene.generation(), generation);
    assert!(import.matches_scene(&scene));
    drop(scene);
    drop(import);
    assert_eq!(finished.resources.peak_live_bytes(), 0);
    assert_eq!(finished.resources.peak_staging_bytes(), 0);
    assert_eq!(finished.resources.attempted_work(), 0);
    assert_eq!(finished.resources.consumed_work(), 0);
}

#[test]
fn invocation_classification_leaves_the_original_error_owned_after_host_and_source_exit() {
    let error = {
        let (mut scene, import) = test_fixtures::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let mut operation = zero_live_storage_plan()
            .start(&mut scene, PostProcessControl::default().into_runtime())
            .expect("empty usage startup has no live storage to admit");
        let cause = operation
            .with_action_execution(|_, active| ScratchVec::<u8>::new(active, 1).map(drop))
            .expect_err("real scratch capacity must be rejected before allocation");
        let finished = operation
            .finish_without_output(None, final_progress())
            .unwrap();
        assert!(finished.evidence.is_none());
        assert!(matches!(
            finished.terminal_cause,
            StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Ledger
        ));
        assert_eq!(finished.control_cause, None);
        assert_eq!(finished.resources.peak_live_bytes(), 0);
        assert_eq!(finished.resources.peak_staging_bytes(), 0);
        assert_eq!(finished.resources.attempted_work(), 0);
        assert_eq!(finished.resources.consumed_work(), 0);
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        PostProcessInvocationFailure::runtime(cause)
    };
    let mut destination = None;
    {
        let status = crate::scene_edit::EditFailure::invocation(error, &mut destination);
        assert!(matches!(status, crate::scene_edit::EditFailure::Invocation));
    }
    let error = destination
        .take()
        .expect("dropping the classification cannot retire the entry-owned error");
    assert!(matches!(
        error.cause(),
        crate::PostProcessInvocationCause::Runtime(StoreRuntimeError::Ledger(
            LedgerCause::LimitExceeded {
                dimension: PostProcessDimension::ScratchBytes,
                class: CounterClass::Live,
                value,
                limit: 0,
            }
        )) if *value > 0
    ));
    assert!(error.control_cause().is_none());
    let original = std::error::Error::source(&error).unwrap();
    let runtime = std::error::Error::source(original)
        .unwrap()
        .downcast_ref::<StoreRuntimeError<PostProcessDimension>>()
        .expect("the entry-owned error retains its original typed runtime cause");
    assert!(matches!(
        runtime,
        StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: PostProcessDimension::ScratchBytes,
            class: CounterClass::Live,
            value,
            limit: 0,
        }) if *value > 0
    ));
}

#[test]
fn completion_classification_preserves_the_original_typed_ledger_cause() {
    let cause = LedgerCause::LimitExceeded {
        dimension: PostProcessDimension::SceneOutput,
        class: CounterClass::Live,
        value: 17,
        limit: 16,
    };
    let failure = PostProcessInvocationFailure::finalization(
        baozi_operation::StoreCompletionError::Ledger(cause.clone()),
    );
    let mut destination = None;
    {
        let status = crate::scene_edit::EditFailure::invocation(failure, &mut destination);
        assert!(matches!(status, crate::scene_edit::EditFailure::Invocation));
    }
    let failure = destination
        .take()
        .expect("the entry owns its original completion error after classification is dropped");
    let crate::PostProcessInvocationCause::Finalization(source) = failure.cause() else {
        panic!("the invocation must retain its original completion failure");
    };
    let completion = std::error::Error::source(failure.cause())
        .unwrap()
        .downcast_ref::<baozi_operation::StoreCompletionError<PostProcessDimension>>()
        .expect("the invocation keeps the product's typed completion cause");
    assert!(std::ptr::eq(source, completion));
    let ledger = std::error::Error::source(completion)
        .unwrap()
        .downcast_ref::<LedgerCause<PostProcessDimension>>()
        .expect("completion keeps the original detailed Ledger cause");
    assert_eq!(ledger, &cause);
    assert!(failure.control_cause().is_none());
    assert!(failure.preparation_resources().is_none());
}
