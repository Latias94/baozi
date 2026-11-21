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
    SemanticBytes,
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
    LedgerLimits::new(4096, &dimensions(retained_byte_limit)).unwrap()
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

fn operation_with_byte_limit(
    control: OperationControl<TestProgress, TestUnit>,
    operation_byte_limit: u64,
) -> TestOperation {
    TestOperation::try_new(
        control,
        LedgerLimits::with_evidence_byte_limit(operation_byte_limit, 4096, &dimensions(4096))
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
fn startup_does_not_poll_cancellation_or_reserve_resource_bytes() {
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
    let (operation, _, _) = try_operation(control, 4096).unwrap();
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
    assert_eq!(finished.resources.peak_live_bytes(), 0);
    assert_eq!(finished.resources.peak_staging_bytes(), 0);
    assert_eq!(finished.resources.attempted_work(), 0);
    assert_eq!(finished.resources.consumed_work(), 0);
}

#[test]
fn output_denial_precedes_generation_and_preserves_the_ledger_cause() {
    let cancellation = crate::CancellationToken::new();
    let (mut operation, _, work) = try_operation(
        OperationControl::default().with_cancellation(cancellation.clone()),
        0,
    )
    .unwrap();
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let candidate =
                execution.with_output_storage::<_, StoreRuntimeError<TestDimension>>(|_| Ok(()))?;
            Ok((candidate, execution.origin()))
        })
        .unwrap();
    let retained = TestDimension::RetainedBytes as usize;
    let before = operation.dimension_state(retained).unwrap().live_bytes();
    let initial_work = operation.dimension_state(work).unwrap();
    let mut built = false;
    let denied =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .with_output_storage(|storage| {
                    storage.build_shared::<_, u8, 0>([], 0, |_control| {
                        built = true;
                        Ok(((), 0))
                    })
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
        .finish_output::<_, ()>(Some((origin, candidate)), Some(17), progress(), || {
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
}

#[test]
fn direct_startup_and_execution_need_no_retained_fallback_product() {
    let (mut operation, bytes, work) = operation(OperationControl::default());
    let backing = operation.dimension_state(bytes).unwrap().live_bytes();
    assert_eq!(backing, 0);
    let initial = operation.dimension_state(work).unwrap();
    let consumed = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            for value in [11, 17, 23] {
                assert_eq!(execution.run_unit(|| value)?, value);
            }
            execution.consumed_work()
        })
        .unwrap();
    assert_eq!(consumed, initial.consumed() + 3);
    let after = operation.dimension_state(work).unwrap();
    assert_eq!(after.attempted(), initial.attempted() + 3);
    assert_eq!(after.consumed(), initial.consumed() + 3);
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
                .with_output_storage(|storage| {
                    storage.build_shared::<_, u8, 0>([], 0, |storage| {
                        let control = storage.execution();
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
    assert_eq!((attempted, consumed), (8, 8));
    assert_eq!(
        operation.dimension_state(retained).unwrap().live_bytes(),
        before
    );
    assert!(operation.dimension(retained).unwrap().peak_live_bytes() > before);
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
    assert!(finished.resources.peak_live_bytes() > before);
    assert_eq!(finished.resources.attempted_work(), attempted);
    assert_eq!(finished.resources.consumed_work(), consumed);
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
        assert_eq!(
            finished.resources.attempted_work(),
            initial.attempted() + completed
        );
        assert_eq!(
            finished.resources.consumed_work(),
            initial.consumed() + completed
        );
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
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.run_unit(|| called = true).map_err(Into::into)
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
            Ok(execution
                .ordinary_storage()
                .reserve(bytes, 4)?
                .bind_storage([0_u8; 4]))
        })
        .unwrap();
    assert_eq!(storage.as_ref(), &[0; 4]);
    assert_eq!(operation.dimension_state(bytes).unwrap().live_bytes(), 4);
    drop(operation);
    assert_eq!(storage.as_ref(), &[0; 4]);
}

#[test]
fn direct_output_outlives_the_ledger_and_keeps_completed_resource_usage() {
    struct Payload(Arc<AtomicUsize>);
    impl Drop for Payload {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let (mut operation, _, _) = operation(OperationControl::default());
    let drops = Arc::new(AtomicUsize::new(0));
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let candidate = execution
                .with_output_storage(|storage| {
                    storage.build_shared::<_, Infallible, 0>([], 0, |storage| {
                        let control = storage.execution();
                        let value = control.run_unit(|| Payload(Arc::clone(&drops)))?;
                        Ok((value, 0))
                    })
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
    let resources = finished.resources;
    let (candidate, generation) = finished.output.unwrap();
    let candidate = candidate.into_inner();
    assert_eq!(generation, 29);
    assert_eq!(drops.load(Ordering::Relaxed), 0);
    drop(candidate);
    assert_eq!(drops.load(Ordering::Relaxed), 1);
    assert_eq!(
        (resources.attempted_work(), resources.consumed_work()),
        (1, 1)
    );
}

#[test]
fn consuming_failure_preserves_escaped_scratch_until_its_owner_drops() {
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
        let scratch_bytes = 4;
        let scratch = operation
            .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                Ok(execution
                    .ordinary_storage()
                    .reserve(bytes, scratch_bytes)?
                    .bind_storage([0_u8; 4]))
            })
            .unwrap();
        let probe = operation.test_shared_probe();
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
                    &LedgerCause::LiveReservationsRemain {
                        bytes: scratch_bytes,
                    }
                ),
                _ => panic!("live scratch must reject completion with its original ledger cause"),
            }
        }
        drop(result);
        assert_eq!(scratch.as_ref(), &[0; 4]);
        assert!(probe.is_available());
        assert_eq!(probe.current_live_bytes(), scratch_bytes);
        drop(scratch);
        assert!(!probe.is_available());
    }
}

#[test]
fn terminal_cleanup_cannot_change_the_first_live_reservation_rejection() {
    use crate::retained::RetainedStorage;
    use std::sync::Mutex;

    let observation_count = Arc::new(AtomicUsize::new(0));
    let observer_storage = Arc::new(Mutex::new(None::<RetainedStorage<[u8; 24]>>));
    let control = OperationControl::default().with_progress_observer({
        let storage = Arc::clone(&observer_storage);
        let calls = Arc::clone(&observation_count);
        move |_| {
            assert!(storage.lock().unwrap().is_some());
            calls.fetch_add(1, Ordering::Relaxed);
            crate::ProgressDecision::Continue
        }
    });
    let (mut operation, _, _) = operation(control);
    let (origin, outside_storage) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            *observer_storage.lock().unwrap() =
                Some(execution.reserve(24)?.bind_storage([0_u8; 24]));
            let outside_storage = execution.reserve(8)?.bind_storage([0_u8; 8]);
            Ok((execution.origin(), outside_storage))
        })
        .unwrap();
    let probe = operation.test_shared_probe();
    drop(observer_storage);
    let finished = operation.finish_output(
        Some((origin, ())),
        None,
        progress(),
        || -> Result<(), u32> {
            panic!("an operation with live scratch cannot reserve a generation")
        },
    );
    match finished {
        Err(cause) => assert_eq!(cause, LedgerCause::LiveReservationsRemain { bytes: 32 }),
        Ok(_) => panic!("the original live reservations must reject completion"),
    }
    assert_eq!(observation_count.load(Ordering::Relaxed), 1);
    assert_eq!(probe.current_live_bytes(), 8);
    assert_eq!(outside_storage.as_ref(), &[0; 8]);
    drop(outside_storage);
    assert!(!probe.is_available());
}

#[test]
fn caught_extension_panic_rejects_a_previously_staged_candidate() {
    let (mut operation, _, _) = operation(OperationControl::default());
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let candidate =
                execution.with_output_storage::<_, StoreRuntimeError<TestDimension>>(|_| Ok(()))?;
            Ok((candidate, execution.origin()))
        })
        .unwrap();
    let result: Result<(), StoreRuntimeError<TestDimension>> =
        operation.with_output_execution(|execution| {
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                execution.run_unit::<()>(|| panic!("extension failed"))
            }));
            assert!(caught.is_err());
            Ok(())
        });
    assert!(result.is_err());
    let generations = AtomicUsize::new(0);
    let finished = operation
        .finish_output(Some((origin, candidate)), None, progress(), || {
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
}

#[test]
fn independent_output_shares_the_original_storage_without_charging_new_work_or_bytes() {
    let (mut source, _, work) = operation(OperationControl::default());
    let (storage, origin) = source
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let storage = execution
                .with_output_storage(|storage| {
                    storage.build_shared::<_, Infallible, 0>([], 0, |storage| {
                        let control = storage.execution();
                        let value = control.run_unit(|| 37_u64)?;
                        Ok((value, 0))
                    })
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
    let storage = storage.into_inner();
    assert_eq!(generation, 11);
    assert!(!source_probe.is_available());
    let (mut target, _, _) = operation(OperationControl::default());
    let retained = TestDimension::RetainedBytes as usize;
    let before = target.dimension_state(retained).unwrap().live_bytes();
    let (shared, origin) = target
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((storage.share(), execution.origin()))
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
    drop(storage);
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
}

#[test]
fn no_output_success_settles_action_work_and_returns_resource_usage() {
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
    assert_eq!(finished.resources.attempted_work(), initial.attempted() + 1);
    assert_eq!(finished.resources.consumed_work(), initial.consumed() + 1);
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
    }
}

#[test]
fn consuming_failure_keeps_raw_scratch_attribution_until_release() {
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
            parts
                .ordinary
                .storage
                .reserve(parts.work.rows(), bytes, 7)
                .unwrap()
        };
        let probe = owner.test_shared_probe();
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
                Err(LedgerCause::LiveReservationsRemain { bytes: 7 })
            ));
        }
        assert!(probe.is_available());
        assert_eq!(probe.current_live_bytes(), 7);
        drop(scratch);
        assert!(!probe.is_available());
    }
}

#[test]
fn startup_and_no_output_completion_need_no_resource_byte_budget() {
    let operation = operation_with_byte_limit(OperationControl::default(), 0);
    let finished = operation.finish_without_output(None, progress()).unwrap();
    assert!(finished.output.is_none());
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.resources.peak_live_bytes(), 0);
    assert_eq!(finished.resources.peak_staging_bytes(), 0);
    assert_eq!(finished.resources.attempted_work(), 0);
    assert_eq!(finished.resources.consumed_work(), 0);
}

#[test]
fn zero_backing_inline_output_uses_no_storage_admission_or_shared_ledger() {
    for counter_only in [false, true] {
        // Power-of-two row counts let the construction envelope equal the retained bytes.
        let [scratch, retained, work] = dimensions(0);
        let mut rows = [
            scratch,
            retained,
            work,
            (TestDimension::SemanticBytes, DimensionPolicy::counter(0, 0)),
        ];
        if counter_only {
            rows[1].1 = DimensionPolicy::counter(0, 0);
        }
        let policy = StoreExecutionPolicy {
            semantic_bytes_dimension: Some(TestDimension::SemanticBytes as usize),
            ..policy()
        };
        let probe = TestOperation::try_new(
            OperationControl::default(),
            LedgerLimits::new(0, &rows).unwrap(),
            policy,
        )
        .unwrap();
        let evidence = probe.coordinator.known_administrative_bytes().unwrap();
        drop(probe);
        let mut operation = TestOperation::try_new(
            OperationControl::default(),
            LedgerLimits::with_evidence_byte_limit(0, evidence, &rows).unwrap(),
            policy,
        )
        .unwrap();
        let (value, origin) = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let value = execution
                    .with_output_storage(|storage| {
                        storage.build_inline::<_, Infallible, 0>([], 0, |storage| {
                            let control = storage.execution();
                            Ok((control.run_unit(|| 37_u64)?, 0))
                        })
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)?;
                Ok((value, execution.origin()))
            })
            .expect("a zero-backing value creates no storage or shared-ledger evidence");
        assert_eq!(
            operation.coordinator.known_administrative_bytes(),
            Some(evidence)
        );
        let completed = operation
            .finish_output(Some((origin, value)), None, progress(), || Ok(19))
            .unwrap();
        assert_eq!(completed.terminal_cause, StoreTerminalCause::Success);
        assert_eq!(completed.resources.attempted_work(), 1);
        assert_eq!(completed.resources.consumed_work(), 1);
        assert_eq!(completed.resources.peak_live_bytes(), 0);
        let (value, generation) = completed.output.unwrap();
        assert_eq!(value.into_inner(), 37);
        assert_eq!(generation, 19);
    }
}

#[test]
fn zero_inline_envelope_rejects_reported_backing_and_keeps_completed_work() {
    let mut operation = operation_with_byte_limit(OperationControl::default(), 0);
    let result =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .with_output_storage(|storage| {
                    storage.build_inline::<_, Infallible, 0>([], 0, |storage| {
                        let control = storage.execution();
                        let bytes = control.run_unit(|| vec![7_u8])?;
                        let actual = bytes.capacity() as u64;
                        Ok((bytes, actual))
                    })
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        });
    assert!(matches!(
        result,
        Err(StoreRuntimeError::ConstructionInvariantUnverified)
    ));
    let completed = operation
        .finish_without_output(Some(91), progress())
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
    let mut operation = operation_with_byte_limit(OperationControl::default(), 4096);
    let bytes = TestDimension::ScratchBytes as usize;
    let scratch = operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.charge_observed([bytes], [3])?;
            Ok(execution
                .ordinary_storage()
                .reserve(bytes, 64)?
                .bind_storage([0_u8; 64]))
        })
        .unwrap();
    assert_eq!(scratch.as_ref(), &[0; 64]);
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let candidate = execution
                .with_output_storage(|storage| {
                    storage.build_shared::<_, Infallible, 0>([], 0, |storage| {
                        let control = storage.execution();
                        Ok((control.run_unit(|| 37_u64)?, 0))
                    })
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            Ok((candidate, execution.origin()))
        })
        .unwrap();
    let header = operation
        .dimension_state(TestDimension::RetainedBytes as usize)
        .unwrap()
        .live_bytes();
    assert!(header > 0);
    let probe = operation.test_shared_probe();
    drop(scratch);
    let generations = AtomicUsize::new(0);
    let finished = operation
        .finish_output(Some((origin, candidate)), None, progress(), || {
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
    let candidate = candidate.into_inner();
    assert_eq!(generation, 29);
    assert_eq!(*candidate.as_ref(), 37);
}

#[test]
fn usage_without_output_keeps_attempted_work_and_the_completed_prefix_of_a_handled_rejection() {
    let mut operation = operation_with_byte_limit(OperationControl::default(), 4096);
    let result = operation
        .with_output_execution::<(), StoreOutputStorageBuildError<u8, TestDimension>>(
            |execution| {
                execution.with_output_storage(|storage| {
                    storage.build_shared::<(), u8, 0>([], 0, |storage| {
                        let control = storage.execution();
                        control.run_unit(|| ())?;
                        control.run_unit(|| ())?;
                        Err(StoreOutputStorageBuildError::Rejected(41))
                    })
                })?;
                Ok(())
            },
        );
    assert!(matches!(
        result,
        Err(StoreOutputStorageBuildError::Rejected(41))
    ));
    let finished = operation
        .finish_without_output(Some(41), progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::Requested && cause.code() == 41
    ));
    assert_eq!(finished.control_cause, None);
    assert_eq!(finished.resources.attempted_work(), 2);
    assert_eq!(finished.resources.consumed_work(), 2);
    assert_eq!(finished.resources.peak_staging_bytes(), 0);
}
