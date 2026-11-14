#![allow(
    clippy::result_large_err,
    reason = "tests retain the exact inline callback and accounting errors"
)]

use std::{
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, CounterClass, LedgerCause,
    StorePreparationFailureClass, StoreTerminalCause,
};

use super::*;
use crate::{PostProcessControl, PostProcessResourceEvidence, test_fixtures};
use baozi_core::__scene_integration::integration::scene_output_lineage;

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
    body: impl FnOnce(&mut DirectEditOperation, u64) -> T,
) -> (DirectStoreFinished<Infallible, Infallible>, T) {
    with_operation_and_cancel_at(polls, &Arc::new(AtomicUsize::new(usize::MAX)), body)
}

fn with_operation_and_cancel_at<T>(
    polls: &Arc<AtomicUsize>,
    cancel_at: &Arc<AtomicUsize>,
    body: impl FnOnce(&mut DirectEditOperation, u64) -> T,
) -> (DirectStoreFinished<Infallible, Infallible>, T) {
    let scene = test_fixtures::canonical_triangle_scene();
    let control = PostProcessControl::default().with_cancellation_signal(CountPolls {
        polls: Arc::clone(polls),
        cancel_at: Arc::clone(cancel_at),
    });
    let account = scene_output_lineage(&scene).account();
    with_test_operation(&scene, control, move |operation| {
        assert!(operation.account().is_same_account(account));
        let initial = operation
            .with_exclusive_execution::<_, StoreInvocationError<PostProcessDimension>>(|active| {
                active.dimension_state(PostProcessDimension::Work as usize)
            })
            .unwrap();
        assert_eq!((initial.attempted(), initial.consumed()), (0, 0));
        let completed = initial.consumed();
        body(operation, completed)
    })
}

fn assert_failed_prefix(
    operation: DirectStoreFinished<Infallible, Infallible>,
    class: StorePreparationFailureClass,
    attempted: u64,
    consumed: u64,
) {
    assert!(operation.output.is_none());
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
    let facts = operation.snapshot.as_ref();
    let work = facts
        .dimension(PostProcessDimension::Work as usize)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (attempted, consumed));
    assert_eq!(facts.current_live_bytes(), 0);
    assert_eq!(facts.active_reservations(), 0);
}

#[test]
fn pending_callback_error_survives_cleanup_with_its_completed_prefix() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let mut physical = [0; 2];
        let mut polls_at_exit = 0;
        let result = operation.with_action_execution(|active| {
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
            operation.with_action_execution(|active| {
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
        let result = operation.with_action_execution(|active| {
            active.begin_action(1)?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial, 1)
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
        let result = operation.with_action_execution(|active| {
            active.begin_action(118)?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial, 1)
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
                (initial + 1, initial + 1, 0)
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
            let scene = test_fixtures::canonical_triangle_scene();
            let control = PostProcessControl::default().with_cancellation_signal(CountPolls {
                polls: Arc::clone(&polls),
                cancel_at: Arc::new(AtomicUsize::new(usize::MAX)),
            });
            let plan = plan_selected_runtime(crate::PostProcessBudgets::default()).unwrap();
            let account = scene_output_lineage(&scene).account();
            let before = account.snapshot();
            let generation = scene.generation();
            let mut operation = plan.start(&scene, control.into_runtime()).unwrap();
            let baseline = operation
                .with_exclusive_execution::<_, StoreInvocationError<PostProcessDimension>>(
                    |active| active.dimension_state(PostProcessDimension::Work as usize),
                )
                .unwrap();
            assert_eq!(baseline.attempted(), baseline.consumed());
            let initial = baseline.consumed();
            let mut physical = [0; 3];
            let mut polls_at_exit = 0;
            let result = operation.with_action_execution(|active| {
                assert_eq!(
                    active
                        .work_counters(PostProcessDimension::Work as usize)
                        .unwrap(),
                    (initial, initial, 0)
                );
                for (index, destination) in physical.iter_mut().enumerate() {
                    run_unit(active, || *destination = index + 1)?;
                    let completed = initial + index as u64 + 1;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (completed, completed, 0)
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
            let direct = operation;
            let finished = direct
                .finish_without_output(requested, final_progress())
                .unwrap();
            assert!(finished.output.is_none());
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
            let facts = finished.snapshot.as_ref();
            assert_eq!(facts.current_live_bytes(), 0);
            assert_eq!(facts.active_reservations(), 0);
            let work = facts
                .dimension(PostProcessDimension::Work as usize)
                .unwrap();
            assert_eq!(
                (work.attempted(), work.consumed()),
                (initial + 3, initial + 3)
            );
            let at_finish = account.snapshot();
            assert!(at_finish.live_retained_bytes() > before.live_retained_bytes());
            assert!(at_finish.live_retained_allocations() > before.live_retained_allocations());
            let expected = (
                facts.current_administrative_bytes(),
                facts.peak_administrative_bytes(),
            );
            let resources = PostProcessResourceEvidence::from_snapshot(finished.snapshot, 0, 0);
            assert_eq!(resources.attempted_work_actions(), initial + 3);
            assert_eq!(resources.consumed_work_actions(), initial + 3);
            assert_eq!(resources.current_administrative_bytes(), expected.0);
            assert_eq!(resources.peak_administrative_bytes(), expected.1);
            assert_eq!(resources.committed_scene_outputs(), 0);
            assert_eq!(resources.published_outcome_evidence_members(), 0);
            assert_eq!(
                resources.work_action_contract(),
                "typed-scene-preparation-actions/v23"
            );
            let after = account.snapshot();
            assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
            assert_eq!(
                after.live_retained_allocations(),
                before.live_retained_allocations()
            );
            assert_eq!(scene.generation(), generation);
            resources
        };
        assert_eq!(resources.current_live_bytes(), 0);
        assert_eq!(resources.active_reservations(), 0);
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
                |active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
                    run_unit(active, || physical = 1)?;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (initial + 1, initial + 1, 0)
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
                move |active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
                    run_unit(active, || *destination = 1)?;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (initial + 1, initial + 1, 0)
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
                |active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
                    let returned = run_unit(active, || {
                        physical = 1;
                        ReturnedDrop(Arc::clone(&drops))
                    })?;
                    assert_eq!(
                        active
                            .work_counters(PostProcessDimension::Work as usize)
                            .unwrap(),
                        (initial + 1, initial + 1, 0)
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
            let result = operation.with_action_execution(|active| {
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
                    (initial + 2, initial + 1, 0)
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
fn scratch_allocation_between_leaves_keeps_one_authority_and_releases_physical_storage() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let before = operation.account().snapshot();
        let mut physical = [0; 2];
        operation
            .with_action_execution(
                |active| -> Result<(), StoreRuntimeError<PostProcessDimension>> {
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
                        (initial + 2, initial + 2, 0)
                    );
                    drop(scratch);
                    run_unit(active, || physical[1] = 2)?;
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(physical, [1, 2]);
        let after = operation.account().snapshot();
        assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            before.live_retained_allocations()
        );
        initial
    });
    assert!(operation.output.is_none());
    assert_eq!(operation.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(operation.control_cause, None);
    let facts = operation.snapshot.as_ref();
    assert_eq!(facts.current_live_bytes(), 0);
    assert_eq!(facts.active_reservations(), 0);
    let scratch = facts
        .dimension(PostProcessDimension::ScratchBytes as usize)
        .unwrap();
    assert_eq!(scratch.current_live_bytes(), 0);
    assert!(scratch.peak_live_bytes() > 0);
    let work = facts
        .dimension(PostProcessDimension::Work as usize)
        .unwrap();
    assert_eq!(
        (work.attempted(), work.consumed()),
        (initial + 3, initial + 3)
    );
}

#[test]
fn work_rejection_after_scratch_allocation_releases_storage_without_completing_future_work() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (operation, initial) = with_operation(&polls, |operation, initial| {
        let before = operation.account().snapshot();
        let mut physical = 0;
        let mut polls_at_exit = 0;
        let result = operation.with_action_execution(|active| {
            run_unit(active, || physical = 1)?;
            active.tighten_dimension_policy(
                PostProcessDimension::Work as usize,
                DimensionPolicy::counter(MAX_WORK, initial + 1),
            )?;
            let scratch = ScratchVec::<u8>::new(active, 3)?;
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
        assert_eq!(polls.load(Ordering::Relaxed), polls_at_exit);
        let after = operation.account().snapshot();
        assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            before.live_retained_allocations()
        );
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
fn final_cancellation_closes_idle_sequences_and_preserves_short_and_full_prefixes() {
    for actions in [0, 1, 31, 32, 33, 255, 256, 257] {
        for inside_checkpoint in [false, true] {
            let polls = Arc::new(AtomicUsize::new(0));
            let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
            let (operation, initial) =
                with_operation_and_cancel_at(&polls, &cancel_at, |operation, initial| {
                    let mut physical = [0_u8; 257];
                    let mut polls_at_exit = 0;
                    let result = operation.with_action_execution(|active| {
                        for destination in physical.iter_mut().take(actions) {
                            run_unit(active, || *destination = 1)?;
                        }
                        let completed = initial + actions as u64;
                        assert_eq!(
                            active
                                .work_counters(PostProcessDimension::Work as usize)
                                .unwrap(),
                            (completed, completed, 0)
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
        let result = operation.with_action_execution(|active| {
            active.begin_action(118)?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial, 1)
            );
            physical[0] = 1;
            active.complete_action()?;
            assert_eq!(
                active
                    .work_counters(PostProcessDimension::Work as usize)
                    .unwrap(),
                (initial + 1, initial + 1, 0)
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
                (initial + 2, initial + 1, 0)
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
            let result = operation.with_action_execution(|active| {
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
fn mapping_scratch_observes_entry_reservation_and_exit_control_before_returning_ownership() {
    use baozi_core::__scene_integration::integration::SceneGeometryPlanStorage;

    // The ordinary allocation boundary intentionally checks entry, reservation and exit.
    for (count, cancel_poll) in [(0, usize::MAX), (0, 1), (usize::MAX, 1), (0, 2), (1, 3)] {
        let scene = test_fixtures::canonical_triangle_scene();
        let plan = plan_selected_runtime(crate::PostProcessBudgets::default()).unwrap();
        let polls = Arc::new(AtomicUsize::new(0));
        let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
        let control = crate::PostProcessControl::default().with_cancellation_signal(CountPolls {
            polls: Arc::clone(&polls),
            cancel_at: Arc::clone(&cancel_at),
        });
        let mut operation = plan.start(&scene, control.into_runtime()).unwrap();
        let before = operation.account().snapshot();
        polls.store(0, Ordering::Relaxed);
        cancel_at.store(cancel_poll, Ordering::Relaxed);
        let entered = std::cell::Cell::new(false);
        let result = operation.with_action_execution(|runtime| {
            entered.set(true);
            SceneGeometryPlanStorage::try_new(
                runtime,
                PostProcessDimension::ScratchBytes as usize,
                count,
            )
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
            _ => panic!("the actual mapping boundary must retain control precedence"),
        }
        assert_eq!(polls.load(Ordering::Relaxed), cancel_poll.min(3));
        let after = operation.account().snapshot();
        assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            before.live_retained_allocations()
        );
        let finished = operation
            .finish_without_output(None, final_progress())
            .unwrap();
        assert!(finished.output.is_none());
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

#[test]
fn invocation_classification_leaves_the_original_error_owned_after_host_and_source_exit() {
    let error = {
        let scene = test_fixtures::canonical_triangle_scene();
        let plan = RuntimePlan {
            limits: LedgerLimits::new(
                0,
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
        };
        match plan.start(&scene, PostProcessControl::default().into_runtime()) {
            Err(error) => error,
            Ok(_) => panic!("the terminal snapshot must obey its real live storage budget"),
        }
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
