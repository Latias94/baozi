use super::*;
use crate::LedgerLimits;
use crate::concrete_store::tests::{TestOwner, TestProgress, TestUnit};
use crate::retained::PreparationFailureCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TestDimension {
    ScratchBytes,
    RetainedBytes,
    Work,
}

type TestOperation = DirectStoreOperation<TestOwner, TestProgress, TestUnit, TestDimension>;

fn operation(control: OperationControl<TestProgress, TestUnit>) -> (TestOperation, usize, usize) {
    try_operation(control, 4096).unwrap()
}

fn try_operation(
    control: OperationControl<TestProgress, TestUnit>,
    retained_byte_limit: u64,
) -> Result<(TestOperation, usize, usize), StoreRuntimeError<TestDimension>> {
    let bytes = TestDimension::ScratchBytes as usize;
    let work = TestDimension::Work as usize;
    let operation = TestOperation::try_new(control, limits(retained_byte_limit), policy())?;
    Ok((operation, bytes, work))
}

fn limits(retained_byte_limit: u64) -> LedgerLimits<TestDimension> {
    LedgerLimits::new(4096, dimensions(retained_byte_limit).into_iter()).unwrap()
}

fn dimensions(retained_byte_limit: u64) -> [(TestDimension, DimensionPolicy); 3] {
    [
        (
            TestDimension::ScratchBytes,
            DimensionPolicy::reservable_bytes(4096, 4096, 4096),
        ),
        (
            TestDimension::RetainedBytes,
            DimensionPolicy::reservable_bytes(4096, 4096, retained_byte_limit),
        ),
        (TestDimension::Work, DimensionPolicy::counter(128, 128)),
    ]
}

fn usage_operation(
    control: OperationControl<TestProgress, TestUnit>,
    operation_byte_limit: u64,
) -> TestOperation {
    TestOperation::try_new(
        control,
        LedgerLimits::for_resource_usage(operation_byte_limit, 4096, dimensions(4096).into_iter())
            .unwrap(),
        policy(),
    )
    .unwrap()
}

fn policy() -> StoreExecutionPolicy {
    StoreExecutionPolicy {
        work_dimension: TestDimension::Work as usize,
        scratch_dimension: TestDimension::ScratchBytes as usize,
        retained_dimension: TestDimension::RetainedBytes as usize,
        semantic_bytes_dimension: None,
    }
}

fn progress() -> crate::FinalProgress<TestProgress, TestUnit> {
    crate::FinalProgress::new(TestProgress::Build, TestUnit::Items, 1)
}

#[test]
fn narrowing_remaining_work_uses_the_original_counter_and_cannot_reopen_it() {
    let (mut operation, _, work) = operation(OperationControl::default());
    let started = std::cell::Cell::new(0_u64);
    let actions = std::cell::Cell::new(0_u64);
    let result =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.run_unit(|| actions.set(actions.get() + 1))?;
            started.set(execution.consumed_work()?);
            execution.tighten_remaining_work(2)?;
            execution.tighten_remaining_work(u64::MAX)?;
            for _ in 0..3 {
                execution.run_unit(|| actions.set(actions.get() + 1))?;
            }
            Ok(())
        });
    assert!(
        matches!(result, Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
        dimension: TestDimension::Work,
        class: crate::CounterClass::Attempted,
        value, limit,
    })) if value == started.get() + 3 && limit == started.get() + 2)
    );
    assert_eq!(actions.get(), 3);
    let state = operation.dimension_state(work).unwrap();
    assert_eq!(state.consumed(), started.get() + 2);
    assert_eq!(state.attempted(), started.get() + 3);
    let finished = operation
        .finish_output::<(), ()>(None, Some(91), progress(), || {
            panic!("a denied work action cannot reserve a generation")
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(code)
        if code.class() == StorePreparationFailureClass::Ledger)
    );
    drop(finished);
}

#[test]
fn startup_admits_failure_storage_before_polling_cancellation() {
    struct AlreadyCancelled(Arc<AtomicUsize>);

    impl crate::CancellationSignal for AlreadyCancelled {
        fn is_cancelled(&self) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            true
        }
    }

    let polls = Arc::new(AtomicUsize::new(0));
    let control =
        OperationControl::default().with_cancellation(AlreadyCancelled(Arc::clone(&polls)));
    let (operation, bytes, _) = try_operation(control, 4096).unwrap();
    assert_eq!(polls.load(Ordering::Relaxed), 0);
    let finished = operation
        .finish_output::<(), ()>(None, Some(17), progress(), || {
            panic!("a cancelled invocation never reserves a generation")
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.control_cause,
        Some(crate::ControlCause::Cancelled { .. })
    ));
    assert!(polls.load(Ordering::Relaxed) > 0);
    assert!(
        finished
            .resources
            .as_ref()
            .dimension(bytes)
            .unwrap()
            .peak_live_bytes()
            > 0
    );
    drop(finished);
}

#[test]
fn output_denial_precedes_generation_and_preserves_the_ledger_cause() {
    let cancellation = crate::CancellationToken::new();
    let (mut operation, _, work) = try_operation(
        OperationControl::default().with_cancellation(cancellation.clone()),
        0,
    )
    .unwrap();
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok(execution.origin())
        })
        .unwrap();
    let retained = TestDimension::RetainedBytes as usize;
    let before = operation.dimension_state(retained).unwrap().live_bytes();
    let initial_work = operation.dimension_state(work).unwrap();
    let mut built = false;
    let denied =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .try_retain_storage::<_, u8, 0>([], 1, 0, |_control| {
                    built = true;
                    Ok(((), 0))
                })
                .map_err(|cause| match cause {
                    StoreOutputStorageBuildError::Runtime(cause) => cause,
                    StoreOutputStorageBuildError::Rejected(_) => unreachable!(),
                })
        });
    assert!(matches!(
        denied,
        Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: TestDimension::RetainedBytes,
            class: crate::CounterClass::Live,
            value,
            limit: 0,
        })) if value > 0
    ));
    assert!(!built);
    assert_eq!(
        operation.dimension_state(retained).unwrap().live_bytes(),
        before
    );
    let after_work = operation.dimension_state(work).unwrap();
    assert_eq!(
        (after_work.attempted(), after_work.consumed()),
        (initial_work.attempted(), initial_work.consumed())
    );
    cancellation.cancel();
    let calls = AtomicUsize::new(0);
    let finished = operation
        .finish_output::<_, ()>(Some((origin, ())), Some(17), progress(), || {
            calls.fetch_add(1, Ordering::Relaxed);
            Err(99)
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(finished.output.is_none());
    assert_eq!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(StorePreparationFailure::from_raw(
            PreparationFailureCode::ledger(),
        ))
    );
    assert!(matches!(
        finished.control_cause,
        Some(crate::ControlCause::Cancelled { .. })
    ));
    drop(finished);
}

#[test]
fn direct_startup_and_execution_need_no_retained_fallback_product() {
    let (mut operation, bytes, work) = operation(OperationControl::default());
    let backing = operation.dimension_state(bytes).unwrap().live_bytes();
    assert!(backing > 0);
    let initial = operation.dimension_state(work).unwrap();
    let counters = operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let positions = [work];
            let value = execution.run_action(positions, [3], 3, || 17)?;
            assert_eq!(value, 17);
            execution.work_counters(work)
        })
        .unwrap();
    assert_eq!(
        (counters.0, counters.1),
        (initial.attempted() + 3, initial.consumed() + 3)
    );
    assert_eq!(
        operation.dimension_state(bytes).unwrap().live_bytes(),
        backing
    );
}

#[test]
fn retained_copy_actions_count_batches_and_poll_at_the_weighted_source_frontier() {
    let cancellation = crate::CancellationToken::new();
    let (mut operation, _, work) =
        operation(OperationControl::default().with_cancellation(cancellation.clone()));
    let completed = std::cell::Cell::new(0_u64);
    let retained = TestDimension::RetainedBytes as usize;
    let before = operation.dimension_state(retained).unwrap().live_bytes();
    let initial_work = operation.dimension_state(work).unwrap();
    let result =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .try_retain_storage::<_, u8, 0>([], 9, 0, |control| {
                    for _ in 0..9 {
                        let completed = &completed;
                        let cancellation = &cancellation;
                        control.run_bounded(32, || {
                            completed.set(completed.get() + 1);
                            cancellation.cancel();
                        })?;
                    }
                    Ok(((), 0))
                })
                .map_err(|cause| match cause {
                    StoreOutputStorageBuildError::Runtime(cause) => cause,
                    StoreOutputStorageBuildError::Rejected(_) => unreachable!(),
                })
        });
    assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
    assert_eq!(completed.get(), 8);
    let after_work = operation.dimension_state(work).unwrap();
    let attempted = after_work.attempted() - initial_work.attempted();
    let consumed = after_work.consumed() - initial_work.consumed();
    assert_eq!((attempted, consumed), (9, 8));
    assert_eq!(
        operation.dimension_state(retained).unwrap().live_bytes(),
        before
    );
    let finished = operation
        .finish_output::<(), ()>(None, Some(17), progress(), || {
            panic!("cancelled source qualification cannot reserve a generation")
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.control_cause,
        Some(crate::ControlCause::Cancelled { .. })
    ));
    assert!(
        finished
            .resources
            .as_ref()
            .dimension(retained)
            .unwrap()
            .peak_live_bytes()
            > before
    );
}

#[test]
fn output_bounded_actions_forward_captured_cost_and_preserve_the_completed_prefix() {
    for (max_cost, expected_writes) in [(94_u16, &[0, 1, 2][..]), (0, &[0][..]), (257, &[0][..])] {
        let cancellation = crate::CancellationToken::new();
        let (mut operation, _, work) =
            operation(OperationControl::default().with_cancellation(cancellation.clone()));
        let initial = operation.dimension_state(work).unwrap();
        let mut writes = Vec::new();
        let result =
            operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution.run_unit(|| writes.push(0))?;
                for index in 1..=3 {
                    execution.run_bounded(max_cost, || {
                        writes.push(index);
                        cancellation.cancel();
                    })?;
                }
                Ok(())
            });
        let control_cause = (max_cost == 94).then_some(crate::ControlCause::Cancelled {
            origin: crate::CancellationOrigin::Signal,
        });
        let expected_cause = control_cause.clone().map_or(
            StoreRuntimeError::ExecutionStopped,
            StoreRuntimeError::Control,
        );
        assert_eq!(result, Err(expected_cause));
        assert_eq!(writes.as_slice(), expected_writes);
        let completed = expected_writes.len() as u64;
        let state = operation.dimension_state(work).unwrap();
        // The required poll or invalid cost rejects the body before another ledger admission.
        assert_eq!(state.attempted(), initial.attempted() + completed);
        assert_eq!(state.consumed(), initial.consumed() + completed);
        let finished = operation
            .finish_output::<(), ()>(None, Some(17), progress(), || {
                panic!("rejected preparation cannot reserve a generation")
            })
            .unwrap();
        assert!(finished.output.is_none());
        assert_eq!(finished.control_cause, control_cause);
        let state = finished.resources.as_ref().dimension(work).unwrap();
        assert_eq!(state.attempted(), initial.attempted() + completed);
        assert_eq!(state.consumed(), initial.consumed() + completed);
    }
}

#[test]
fn direct_execution_observes_cancellation_before_the_action() {
    let cancellation = crate::CancellationToken::new();
    let (mut operation, _, work) =
        operation(OperationControl::default().with_cancellation(cancellation.clone()));
    cancellation.cancel();
    let before_work = operation.dimension_state(work).unwrap();
    let mut called = false;
    let result =
        operation.with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let positions = [work];
            execution.run_action(positions, [1], 1, || called = true)
        });
    assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
    assert!(!called);
    assert_eq!(operation.dimension_state(work).unwrap(), before_work);
}

#[test]
fn direct_storage_survives_the_execution_and_operation_owners() {
    let (mut operation, bytes, _) = operation(OperationControl::default());
    let storage = operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.allocate_bytes(bytes, 4)
        })
        .unwrap();
    assert!(storage.as_ref().is_empty());
    let capacity = storage.as_ref().capacity();
    assert!(capacity >= 4);
    assert!(
        operation.dimension_state(bytes).unwrap().live_bytes() >= u64::try_from(capacity).unwrap()
    );
    drop(operation);
    assert_eq!(storage.as_ref().capacity(), capacity);
    assert!(storage.as_ref().is_empty());
}

#[test]
fn direct_output_and_typed_snapshot_drop_independently_without_retaining_the_ledger() {
    struct Payload(Arc<AtomicUsize>);
    impl Drop for Payload {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    for snapshot_first in [false, true] {
        let (mut operation, _, work) = operation(OperationControl::default());
        let drops = Arc::new(AtomicUsize::new(0));
        let (candidate, origin) = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let candidate = execution
                    .try_retain_storage::<_, std::convert::Infallible, 0>([], 1, 0, |control| {
                        let value = control.run_unit(|| Payload(Arc::clone(&drops)))?;
                        Ok((value, 0))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)?;
                Ok((candidate, execution.origin()))
            })
            .unwrap();
        let probe = operation.test_shared_probe();
        assert!(probe.is_available());
        let generations = AtomicUsize::new(0);
        let finished = operation
            .finish_output(Some((origin, candidate)), None, progress(), || {
                generations.fetch_add(1, Ordering::Relaxed);
                Ok(29)
            })
            .unwrap();
        assert_eq!(generations.load(Ordering::Relaxed), 1);
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        assert_eq!(finished.control_cause, None);
        assert!(!probe.is_available());
        let snapshot: crate::retained::RetainedStorage<crate::LedgerSnapshot> = finished.resources;
        let (candidate, generation) = finished.output.unwrap();
        assert_eq!(generation, 29);
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        if snapshot_first {
            drop(snapshot);
            assert_eq!(drops.load(Ordering::Relaxed), 0);
            drop(candidate);
        } else {
            drop(candidate);
            assert_eq!(drops.load(Ordering::Relaxed), 1);
            let work = snapshot.as_ref().dimension(work).unwrap();
            assert_eq!((work.attempted(), work.consumed()), (1, 1));
            drop(snapshot);
        }
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn consuming_failure_releases_terminal_storage_after_escaped_scratch() {
    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("candidate cleanup failed");
        }
    }

    for unwind in [false, true] {
        let (mut operation, bytes, _) = operation(OperationControl::default());
        let origin = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                Ok(execution.origin())
            })
            .unwrap();
        let scratch = operation
            .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution.allocate_bytes(bytes, 4)
            })
            .unwrap();
        let scratch_bytes = u64::try_from(scratch.as_ref().capacity()).unwrap();
        assert!(scratch_bytes >= 4);
        let probe = operation.test_shared_probe();
        assert!(probe.terminal_backing_capacity() > 0);
        let generations = AtomicUsize::new(0);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation.finish_output(
                Some((origin, unwind.then(|| PanicOnDrop))),
                unwind.then_some(17),
                progress(),
                || {
                    generations.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                },
            )
        }));
        assert_eq!(generations.load(Ordering::Relaxed), 0);
        if unwind {
            assert!(result.is_err());
        } else {
            match &result {
                Ok(Err(cause)) => assert_eq!(
                    cause,
                    &StoreCompletionError::Ledger(LedgerCause::LiveReservationsRemain {
                        bytes: scratch_bytes,
                    })
                ),
                _ => panic!("live scratch must reject completion with its original ledger cause"),
            }
        }
        drop(result);
        assert_eq!(
            u64::try_from(scratch.as_ref().capacity()).unwrap(),
            scratch_bytes
        );
        assert!(probe.is_available());
        assert_eq!(probe.terminal_backing_capacity(), 0);
        assert_eq!(probe.current_live_bytes(), scratch_bytes);
        drop(scratch);
        assert!(!probe.is_available());
    }
}

#[test]
fn caught_extension_panic_rejects_a_previously_staged_candidate() {
    let (mut operation, _, work) = operation(OperationControl::default());
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok(execution.origin())
        })
        .unwrap();
    let result: Result<(), StoreRuntimeError<TestDimension>> =
        operation.with_exclusive_execution(|execution| {
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                execution.run_action([work], [1], 1, || panic!("extension failed"))
            }));
            assert!(caught.is_err());
            execution.settle_returned_callback();
            Ok(())
        });
    assert!(result.is_err());
    let generations = AtomicUsize::new(0);
    let finished = operation
        .finish_output(Some((origin, ())), None, progress(), || {
            generations.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .unwrap();
    assert_eq!(generations.load(Ordering::Relaxed), 0);
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
    ));
    drop(finished);
}

#[test]
fn independent_output_shares_the_original_storage_without_charging_new_work_or_bytes() {
    let (mut source, _, work) = operation(OperationControl::default());
    let (storage, origin) = source
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let storage = execution
                .try_retain_storage::<_, std::convert::Infallible, 0>([], 1, 0, |control| {
                    let value = control.run_unit(|| 37_u64)?;
                    Ok((value, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            Ok((storage, execution.origin()))
        })
        .unwrap();
    let source_probe = source.test_shared_probe();
    let finished = source
        .finish_output(Some((origin, storage)), None, progress(), || Ok(11))
        .unwrap();
    let (storage, generation) = finished.output.unwrap();
    assert_eq!(generation, 11);
    assert!(!source_probe.is_available());
    drop(finished.resources);
    let (mut target, _, _) = operation(OperationControl::default());
    let retained = TestDimension::RetainedBytes as usize;
    let before = target.dimension_state(retained).unwrap().live_bytes();
    let (shared, origin) = target
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((execution.try_share_storage(&storage)?, execution.origin()))
        })
        .unwrap();
    assert!(std::ptr::eq(storage.as_ref(), shared.as_ref()));
    let shared_work = target.dimension_state(work).unwrap();
    assert_eq!((shared_work.attempted(), shared_work.consumed()), (0, 0));
    assert_eq!(
        target.dimension_state(retained).unwrap().live_bytes(),
        before
    );
    let finished = target
        .finish_output(Some((origin, shared)), None, progress(), || Ok(12))
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    let (shared, generation) = finished.output.unwrap();
    assert_eq!(generation, 12);
    drop((storage, finished.resources));
    assert_eq!(*shared.as_ref(), 37);
}

#[test]
fn output_required_completion_still_rejects_a_missing_candidate_without_generation() {
    let (operation, _, _) = operation(OperationControl::default());
    let generations = AtomicUsize::new(0);
    let finished = operation
        .finish_output::<(), ()>(None, None, progress(), || {
            generations.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(generations.load(Ordering::Relaxed), 0);
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Requested)
    );
    drop(finished);
}

#[test]
fn no_output_success_settles_action_work_and_retains_only_the_admitted_snapshot() {
    let (mut operation, _, work) = operation(OperationControl::default());
    let initial = operation.dimension_state(work).unwrap();
    operation
        .with_action_execution::<_, StoreRuntimeError<TestDimension>>(|actions| {
            actions.begin_action(1)?;
            actions.complete_action()
        })
        .unwrap();
    let finished = operation.finish_without_output(None, progress()).unwrap();
    assert!(finished.output.is_none());
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.control_cause, None);
    let work = finished.resources.as_ref().dimension(work).unwrap();
    assert_eq!(work.attempted(), initial.attempted() + 1);
    assert_eq!(work.consumed(), initial.consumed() + 1);
    drop(finished);
}

#[test]
fn no_output_rejects_an_unfinished_action_and_a_swallowed_body_error() {
    for pending in [false, true] {
        let (mut operation, _, _) = operation(OperationControl::default());
        let result =
            operation.with_action_execution::<_, StoreRuntimeError<TestDimension>>(|actions| {
                if pending {
                    actions.begin_action(1)?;
                    Ok(())
                } else {
                    Err(StoreRuntimeError::SuccessOutcomeRejected)
                }
            });
        assert!(result.is_err());
        let finished = operation.finish_without_output(None, progress()).unwrap();
        assert!(finished.output.is_none());
        assert!(
            matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph)
        );
    }
}

#[test]
fn no_output_preserves_a_swallowed_ledger_cause_over_requested_and_final_control() {
    let cancellation = crate::CancellationToken::new();
    let (mut operation, _, work) =
        operation(OperationControl::default().with_cancellation(cancellation.clone()));
    let result =
        operation.with_action_execution::<_, StoreRuntimeError<TestDimension>>(|actions| {
            actions.begin_action(1)?;
            actions.complete_action()?;
            assert!(matches!(
                actions.tighten_dimension_policy(work, DimensionPolicy::counter(0, 0)),
                Err(StoreRuntimeError::Ledger(_))
            ));
            Ok(())
        });
    assert_eq!(result, Err(StoreRuntimeError::ExecutionStopped));
    operation.record_requested_failure(17);
    cancellation.cancel();
    let finished = operation
        .finish_without_output(Some(19), progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Ledger)
    );
    assert!(matches!(
        finished.control_cause,
        Some(crate::ControlCause::Cancelled { .. })
    ));
    drop(finished);
}

#[test]
fn no_output_keeps_requested_failure_provisional_until_final_control() {
    for cancelled in [false, true] {
        let observed = Arc::new(AtomicUsize::new(0));
        let observer_calls = Arc::clone(&observed);
        let (operation, _, _) = operation(OperationControl::default().with_progress_observer(
            move |_| {
                observer_calls.fetch_add(1, Ordering::Relaxed);
                if cancelled {
                    crate::ProgressDecision::Cancel
                } else {
                    crate::ProgressDecision::Continue
                }
            },
        ));
        let finished = operation
            .finish_without_output(Some(17), progress())
            .unwrap();
        assert_eq!(observed.load(Ordering::Relaxed), 1);
        assert!(finished.output.is_none());
        if cancelled {
            assert!(
                matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Control)
            );
            assert!(matches!(
                finished.control_cause,
                Some(crate::ControlCause::Cancelled { .. })
            ));
        } else {
            assert!(
                matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Requested && cause.code() == 17)
            );
            assert_eq!(finished.control_cause, None);
        }
    }
}

#[test]
fn no_output_distinguishes_success_handled_body_rejection_and_swallowed_body_error() {
    for (known_error, requested) in [(false, None), (true, Some(41)), (true, None)] {
        let (mut operation, _, _) = operation(OperationControl::default());
        let result =
            operation.with_action_execution::<_, StoreRuntimeError<TestDimension>>(|actions| {
                actions.begin_action(1)?;
                actions.complete_action()?;
                if known_error {
                    Err(StoreRuntimeError::SuccessOutcomeRejected)
                } else {
                    Ok(())
                }
            });
        assert_eq!(result.is_err(), known_error);
        let finished = operation
            .finish_without_output(requested, progress())
            .unwrap();
        assert!(finished.output.is_none());
        match (known_error, requested, finished.terminal_cause) {
            (false, None, StoreTerminalCause::Success) => {}
            (true, Some(41), StoreTerminalCause::Failure(cause)) => {
                assert_eq!(cause.class(), StorePreparationFailureClass::Requested);
                assert_eq!(cause.code(), 41);
            }
            (true, None, StoreTerminalCause::Failure(cause)) => {
                assert_eq!(cause.class(), StorePreparationFailureClass::ProductGraph);
            }
            _ => panic!("no-output completion lost the body's handling disposition"),
        }
        drop(finished);
    }
}

#[test]
fn consuming_failure_discards_terminal_backing_while_scratch_keeps_ledger_alive() {
    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("candidate cleanup failed");
        }
    }

    for unwind in [false, true] {
        let (mut owner, bytes, _) = operation(OperationControl::default());
        let origin = StoreOutputOrigin {
            identity: owner.identity(),
        };
        let scratch = {
            let mut parts = owner.exclusive_parts().unwrap();
            parts.ordinary.storage.reserve(bytes, 7).unwrap()
        };
        let probe = owner.test_shared_probe();
        assert!(probe.terminal_backing_capacity() > 0);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            owner.finish_output(
                unwind.then(|| (origin, PanicOnDrop)),
                Some(17),
                progress(),
                || Ok(()),
            )
        }));
        if unwind {
            assert!(result.is_err());
        } else {
            assert!(matches!(
                result.unwrap(),
                Err(StoreCompletionError::Ledger(
                    LedgerCause::LiveReservationsRemain { bytes: 7 }
                ))
            ));
        }
        assert!(probe.is_available());
        assert_eq!(probe.terminal_backing_capacity(), 0);
        assert_eq!(probe.current_live_bytes(), 7);
        drop(scratch);
        assert!(!probe.is_available());
    }
}

#[test]
fn usage_startup_needs_no_terminal_storage_and_full_finish_rejects_missing_backing() {
    let operation = usage_operation(OperationControl::default(), 0);
    assert!(operation.terminal_storage.is_none());
    let finished = operation
        .finish_without_output_with_usage(None, progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.resources.peak_live_bytes(), 0);
    assert_eq!(finished.resources.peak_staging_bytes(), 0);
    assert_eq!(finished.resources.attempted_work(), 0);
    assert_eq!(finished.resources.consumed_work(), 0);

    let operation = usage_operation(OperationControl::default(), 0);
    assert!(matches!(
        operation.finish_without_output(None, progress()),
        Err(StoreCompletionError::Ledger(
            LedgerCause::FinalSnapshotShapeMismatch
        ))
    ));

    let mut operation = usage_operation(OperationControl::default(), 4096);
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let candidate = execution
                .try_retain_storage::<_, Infallible, 0>([], 1, 0, |control| {
                    Ok((control.run_unit(|| 37_u64)?, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            Ok((candidate, execution.origin()))
        })
        .unwrap();
    let probe = operation.test_shared_probe();
    assert!(matches!(
        operation.finish_output(Some((origin, candidate)), None, progress(), || Ok(())),
        Err(StoreCompletionError::Ledger(
            LedgerCause::FinalSnapshotShapeMismatch
        ))
    ));
    assert!(!probe.is_available());
}

#[test]
fn zero_backing_inline_output_uses_no_storage_admission_or_shared_ledger() {
    let probe = usage_operation(OperationControl::default(), 0);
    let evidence = probe
        .coordinator
        .as_ref()
        .unwrap()
        .known_administrative_bytes()
        .unwrap();
    drop(probe);
    for counter_only in [false, true] {
        let mut rows = dimensions(0);
        if counter_only {
            rows[1].1 = DimensionPolicy::counter(0, 0);
        }
        let mut operation = TestOperation::try_new(
            OperationControl::default(),
            LedgerLimits::for_resource_usage(0, evidence, rows.into_iter()).unwrap(),
            policy(),
        )
        .unwrap();
        assert_eq!(
            operation
                .coordinator
                .as_ref()
                .unwrap()
                .known_administrative_bytes(),
            Some(evidence)
        );
        let (mut value, origin) = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let value = execution
                    .try_retain_inline_storage::<_, Infallible, 0>([], 1, 0, |control| {
                        Ok((control.run_unit(|| 37_u64)?, 0))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)?;
                Ok((value, execution.origin()))
            })
            .expect("a zero-backing value creates no storage or shared-ledger evidence");
        value.prepare_retained_output().unwrap();
        assert_eq!(
            operation
                .coordinator
                .as_ref()
                .unwrap()
                .known_administrative_bytes(),
            Some(evidence)
        );
        let completed = operation
            .finish_output_with_usage(Some((origin, value)), None, progress(), || Ok(19))
            .unwrap();
        assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
        assert_eq!(completed.resources.attempted_work(), 1);
        assert_eq!(completed.resources.consumed_work(), 1);
        assert_eq!(completed.resources.peak_live_bytes(), 0);
        let (value, generation) = completed.output.unwrap();
        assert_eq!(*value.as_ref(), 37);
        assert_eq!(generation, 19);
    }
}

#[test]
fn zero_inline_envelope_rejects_reported_backing_and_keeps_completed_work() {
    let mut operation = usage_operation(OperationControl::default(), 0);
    let result =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .try_retain_inline_storage::<_, Infallible, 0>([], 1, 0, |control| {
                    let bytes = control.run_unit(|| vec![7_u8])?;
                    let actual = bytes.capacity() as u64;
                    Ok((bytes, actual))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        });
    assert!(matches!(
        result,
        Err(StoreRuntimeError::ConstructionInvariantUnverified)
    ));
    let completed = operation
        .finish_without_output_with_usage(Some(91), progress())
        .unwrap();
    assert!(matches!(
        completed.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
    ));
    assert_eq!(completed.resources.attempted_work(), 1);
    assert_eq!(completed.resources.consumed_work(), 1);
    assert_eq!(completed.resources.peak_live_bytes(), 0);
}

#[test]
fn usage_output_observes_original_roles_and_destroys_the_ledger_before_returning_owners() {
    let mut operation = usage_operation(OperationControl::default(), 4096);
    let bytes = TestDimension::ScratchBytes as usize;
    let scratch = operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.run_action([bytes], [3], 1, || ())?;
            execution.allocate_bytes(bytes, 64)
        })
        .unwrap();
    assert_eq!(scratch.as_ref().capacity(), 64);
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let candidate = execution
                .try_retain_storage::<_, Infallible, 0>([], 1, 0, |control| {
                    Ok((control.run_unit(|| 37_u64)?, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            Ok((candidate, execution.origin()))
        })
        .unwrap();
    let header = crate::retained::SharedRetainedStorage::<u64>::header_bytes().unwrap();
    let probe = operation.test_shared_probe();
    assert_eq!(probe.terminal_backing_capacity(), 0);
    drop(scratch);
    let generations = AtomicUsize::new(0);
    let finished = operation
        .finish_output_with_usage(Some((origin, candidate)), None, progress(), || {
            generations.fetch_add(1, Ordering::Relaxed);
            Ok(29)
        })
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.control_cause, None);
    assert_eq!(generations.load(Ordering::Relaxed), 1);
    assert!(!probe.is_available());
    assert_eq!(finished.resources.peak_live_bytes(), 64 + header);
    assert_eq!(finished.resources.peak_staging_bytes(), 64);
    assert_eq!(finished.resources.attempted_work(), 1);
    assert_eq!(finished.resources.consumed_work(), 1);
    let (candidate, generation) = finished.output.unwrap();
    assert_eq!(generation, 29);
    assert_eq!(*candidate.as_ref(), 37);
}

#[test]
fn usage_without_output_keeps_attempted_work_and_the_completed_prefix_of_a_handled_rejection() {
    let mut operation = usage_operation(OperationControl::default(), 4096);
    let result = operation
        .with_output_execution::<(), StoreOutputStorageBuildError<u8, TestDimension>>(
            |execution| {
                execution.try_retain_storage::<(), u8, 0>([], 5, 0, |control| {
                    control.run_unit(|| ())?;
                    control.run_unit(|| ())?;
                    Err(StoreOutputStorageBuildError::Rejected(41))
                })?;
                Ok(())
            },
        );
    assert!(matches!(
        result,
        Err(StoreOutputStorageBuildError::Rejected(41))
    ));
    let finished = operation
        .finish_without_output_with_usage(Some(41), progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::Requested && cause.code() == 41
    ));
    assert_eq!(finished.control_cause, None);
    assert_eq!(finished.resources.attempted_work(), 5);
    assert_eq!(finished.resources.consumed_work(), 2);
    assert_eq!(finished.resources.peak_staging_bytes(), 0);
}
