#![allow(
    clippy::result_large_err,
    reason = "the actual direct completion and storage fixtures preserve allocation-free inline failures"
)]

use super::*;
use crate::LedgerLimits;
use crate::concrete_store::tests::{TestOwner, TestProgress, TestUnit, test_account, test_factory};
use crate::retained::PreparationFailureCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TestPhase {
    Build,
    Snapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TestDimension {
    ScratchBytes,
    RetainedBytes,
    Work,
}

type TestOperation =
    DirectStoreOperation<TestOwner, TestProgress, TestUnit, TestPhase, TestDimension>;

fn operation(
    control: OperationControl<TestProgress, TestUnit>,
) -> (
    crate::PhysicalStorageAccountFactory,
    TestOperation,
    TestPhase,
    TestDimension,
    TestDimension,
) {
    let factory = test_factory();
    let (operation, phase, bytes, work) = try_operation(control, &factory, 4096).unwrap();
    (factory, operation, phase, bytes, work)
}

fn try_operation(
    control: OperationControl<TestProgress, TestUnit>,
    factory: &crate::PhysicalStorageAccountFactory,
    retained_byte_limit: u64,
) -> Result<
    (TestOperation, TestPhase, TestDimension, TestDimension),
    StoreRuntimeError<TestDimension>,
> {
    let phase = TestPhase::Build;
    let bytes = TestDimension::ScratchBytes;
    let work = TestDimension::Work;
    let operation = TestOperation::try_new(
        control,
        limits(retained_byte_limit),
        &[TestPhase::Build, TestPhase::Snapshot],
        test_account(factory),
        RetainedStoreSharePlan::new(work, work),
        policy(),
        TestPhase::Snapshot,
    )?;
    Ok((operation, phase, bytes, work))
}

fn limits(retained_byte_limit: u64) -> LedgerLimits<TestDimension> {
    LedgerLimits::new(
        4096,
        [
            (
                TestDimension::ScratchBytes,
                DimensionPolicy::reservable_bytes(4096, 4096, 0, 4096),
            ),
            (
                TestDimension::RetainedBytes,
                DimensionPolicy::reservable_bytes(4096, 4096, 0, retained_byte_limit),
            ),
            (TestDimension::Work, DimensionPolicy::counter(128, 128, 0)),
        ],
    )
    .unwrap()
}

fn policy() -> StoreExecutionPolicy<TestPhase, TestDimension> {
    StoreExecutionPolicy {
        phase: TestPhase::Build,
        work_dimension: TestDimension::Work,
        scratch_dimension: TestDimension::ScratchBytes,
        retained_dimension: TestDimension::RetainedBytes,
        semantic_bytes_dimension: None,
    }
}

fn derived_operation(
    source: &crate::retained::StoreOutputLineage,
    control: OperationControl<TestProgress, TestUnit>,
) -> TestOperation {
    TestOperation::try_new_derived(
        control,
        limits(4096),
        &[TestPhase::Build, TestPhase::Snapshot],
        source,
        RetainedStoreSharePlan::new(TestDimension::Work, TestDimension::Work),
        policy(),
        TestPhase::Snapshot,
    )
    .unwrap()
}

fn progress() -> crate::FinalProgress<TestProgress, TestUnit> {
    crate::FinalProgress::new(TestProgress::Build, TestUnit::Items, 1)
}

#[test]
fn narrowing_remaining_work_uses_the_original_counter_and_cannot_reopen_it() {
    let (factory, mut operation, _, _, work) = operation(OperationControl::default());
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
    assert_eq!(factory.snapshot().live_accounts(), 0);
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

    let factory = test_factory();
    let polls = Arc::new(AtomicUsize::new(0));
    let control =
        OperationControl::default().with_cancellation(AlreadyCancelled(Arc::clone(&polls)));
    let (operation, _, bytes, _) = try_operation(control, &factory, 4096).unwrap();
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
            .snapshot
            .as_ref()
            .phase(TestPhase::Snapshot)
            .is_some()
    );
    assert!(finished.snapshot.as_ref().dimension(bytes).is_some());
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn output_denial_precedes_generation_and_preserves_the_ledger_cause() {
    let factory = test_factory();
    let cancellation = crate::CancellationToken::new();
    let (mut operation, _, _, work) = try_operation(
        OperationControl::default().with_cancellation(cancellation.clone()),
        &factory,
        0,
    )
    .unwrap();
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok(execution.origin())
        })
        .unwrap();
    let before = operation.account().snapshot();
    let initial_work = operation.dimension_state(work).unwrap();
    let mut built = false;
    let denied =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .try_retain_storage::<_, u8, 0>([], 1, 0, |_control| {
                    built = true;
                    Ok(((), 0, 0))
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
    assert_eq!(operation.account().snapshot(), before);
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
    assert_eq!(
        finished
            .snapshot
            .as_ref()
            .dimension(TestDimension::RetainedBytes)
            .unwrap()
            .committed(),
        0
    );
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn rejected_candidate_destruction_poison_returns_containment() {
    struct PanicOnDrop(Arc<AtomicUsize>);

    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
            panic!("retained candidate destructor failed");
        }
    }

    let factory = test_factory();
    let (mut operation, _, _, _) =
        try_operation(OperationControl::default(), &factory, 4096).unwrap();
    let drops = Arc::new(AtomicUsize::new(0));
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let candidate = execution
                .try_retain_storage::<_, u8, 0>([], 1, 0, |control| {
                    control.run_unit(|| ())?;
                    Ok((PanicOnDrop(Arc::clone(&drops)), 0, 0))
                })
                .map_err(|cause| match cause {
                    StoreOutputStorageBuildError::Runtime(cause) => cause,
                    StoreOutputStorageBuildError::Rejected(_) => unreachable!(),
                })?;
            Ok((candidate, execution.origin()))
        })
        .unwrap();
    let result =
        operation.finish_output::<_, ()>(Some((origin, candidate)), Some(17), progress(), || {
            panic!("a rejected candidate never reserves a generation")
        });
    assert!(matches!(
        result,
        Err(StorePrepareError::FinalizationContainment(_))
    ));
    assert_eq!(drops.load(Ordering::Relaxed), 1);
}

#[test]
fn direct_startup_and_execution_need_no_retained_fallback_product() {
    let (_factory, mut operation, _, _, work) = operation(OperationControl::default());
    let backing = operation.account().snapshot();
    assert!(backing.live_retained_bytes() > 0);
    assert_eq!(backing.live_retained_allocations(), 2);
    let initial = operation.dimension_state(work).unwrap();
    let counters = operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let layout = execution.bind_group([work])?;
            let value = execution.run_action(layout, [3], 3, || 17)?;
            assert_eq!(value, 17);
            execution.work_counters(work)
        })
        .unwrap();
    assert_eq!(
        (counters.0, counters.1),
        (initial.attempted() + 3, initial.consumed() + 3)
    );
    assert_eq!(
        operation.account().snapshot().live_retained_allocations(),
        2
    );
}

#[test]
fn retained_copy_actions_count_batches_and_poll_at_the_weighted_source_frontier() {
    let cancellation = crate::CancellationToken::new();
    let (_factory, mut operation, _, _, work) =
        operation(OperationControl::default().with_cancellation(cancellation.clone()));
    let completed = std::cell::Cell::new(0_u64);
    let before = operation.account().snapshot();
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
                    Ok(((), 0, 0))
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
    // Physical handle sharing also consumes work; only the denied ninth batch is unfinished.
    assert_eq!(attempted - consumed, 1);
    let after = operation.account().snapshot();
    assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        before.live_retained_allocations()
    );
    assert!(after.peak_retained_bytes() > before.peak_retained_bytes());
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
}

#[test]
fn direct_execution_observes_cancellation_before_the_action() {
    let cancellation = crate::CancellationToken::new();
    let (_factory, mut operation, _, _, work) =
        operation(OperationControl::default().with_cancellation(cancellation.clone()));
    cancellation.cancel();
    let mut called = false;
    let result =
        operation.with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let layout = execution.bind_group([work])?;
            execution.run_action(layout, [1], 1, || called = true)
        });
    assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
    assert!(!called);
    assert_eq!(
        operation.account().snapshot().live_retained_allocations(),
        2
    );
}

#[test]
fn direct_storage_uses_the_existing_physical_owner_after_execution_ends() {
    let (factory, mut operation, phase, bytes, _) = operation(OperationControl::default());
    let storage = operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.allocate_bytes(phase, bytes, 4)
        })
        .unwrap();
    assert!(storage.as_ref().is_empty());
    assert!(storage.as_ref().capacity() >= 4);
    assert!(operation.account().snapshot().live_retained_bytes() >= 4);
    drop(operation);
    assert!(storage.as_ref().capacity() >= 4);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(storage);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_output_and_typed_snapshot_keep_the_original_account_until_the_last_owner() {
    for snapshot_first in [false, true] {
        let (factory, mut operation, _, _, _) = operation(OperationControl::default());
        let (candidate, origin) = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let candidate = execution
                    .try_retain_storage::<_, u8, 0>([], 1, 0, |control| {
                        control.run_unit(|| ())?;
                        Ok(((), 0, 0))
                    })
                    .map_err(|cause| match cause {
                        StoreOutputStorageBuildError::Runtime(cause) => cause,
                        StoreOutputStorageBuildError::Rejected(_) => unreachable!(),
                    })?;
                Ok((candidate, execution.origin()))
            })
            .unwrap();
        let generations = AtomicUsize::new(0);
        let finished = operation
            .finish_output(Some((origin, candidate)), None, progress(), || {
                generations.fetch_add(1, Ordering::Relaxed);
                Ok(29)
            })
            .unwrap();
        assert_eq!(generations.load(Ordering::Relaxed), 1);
        assert_eq!(u64::from(finished.output.is_some()), 1);
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        assert_eq!(finished.control_cause, None);
        let snapshot: crate::retained::RetainedStorage<
            crate::LedgerSnapshot<TestPhase, TestDimension>,
        > = finished.snapshot;
        assert_eq!(
            snapshot
                .as_ref()
                .dimension(TestDimension::RetainedBytes)
                .unwrap()
                .committed(),
            0
        );
        let (candidate, generation, lineage) = finished.output.unwrap();
        assert_eq!(generation, 29);
        let output = (candidate, lineage);
        if snapshot_first {
            drop(snapshot);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            drop(output);
        } else {
            drop(output);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            drop(snapshot);
        }
        assert_eq!(factory.snapshot().live_accounts(), 0);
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
        let (factory, mut operation, phase, bytes, _) = operation(OperationControl::default());
        let origin = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                Ok(execution.origin())
            })
            .unwrap();
        let scratch = operation
            .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution.allocate_bytes(phase, bytes, 4)
            })
            .unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation.finish_output(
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
                result,
                Ok(Err(StorePrepareError::FinalizationContainment(_)))
            ));
        }
        drop(result);
        drop(scratch);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn caught_extension_panic_rejects_a_previously_staged_candidate() {
    let (factory, mut operation, _, _, work) = operation(OperationControl::default());
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok(execution.origin())
        })
        .unwrap();
    let result: Result<(), StoreRuntimeError<TestDimension>> =
        operation.with_exclusive_execution(|execution| {
            let layout = execution.bind_group([work])?;
            let caught = execution.run_extension(layout, [1], 1, || panic!("extension failed"))?;
            assert!(matches!(caught, StoreExtensionResult::Panicked));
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
    assert_eq!(
        finished
            .snapshot
            .as_ref()
            .dimension(TestDimension::RetainedBytes)
            .unwrap()
            .committed(),
        0
    );
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn derived_output_shares_the_original_storage_and_keeps_its_real_account_alive() {
    let (factory, mut source, _, _, work) = operation(OperationControl::default());
    let (storage, origin) = source
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let storage = execution
                .try_retain_storage::<_, std::convert::Infallible, 0>([], 1, 0, |control| {
                    let value = control.run_unit(|| 37_u64)?;
                    Ok((value, 0, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            Ok((storage, execution.origin()))
        })
        .unwrap();
    let finished = source
        .finish_output(Some((origin, storage)), None, progress(), || Ok(11))
        .unwrap();
    let (storage, _, lineage) = finished.output.unwrap();
    drop(finished.snapshot);
    let mut derived = derived_operation(&lineage, OperationControl::default());
    assert!(derived.account().is_same_account(lineage.account()));
    let initial = derived.dimension_state(work).unwrap();
    let (shared, origin) = derived
        .with_output_execution_from::<_, StoreRuntimeError<TestDimension>>(&lineage, |execution| {
            Ok((execution.try_share_storage(&storage)?, execution.origin()))
        })
        .unwrap();
    assert!(std::ptr::eq(storage.as_ref(), shared.as_ref()));
    let shared_work = derived.dimension_state(work).unwrap();
    assert_eq!(shared_work.attempted(), initial.attempted() + 2);
    assert_eq!(shared_work.consumed(), initial.consumed() + 2);
    let finished = derived
        .finish_output(Some((origin, shared)), None, progress(), || Ok(12))
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    let (shared, generation, derived_lineage) = finished.output.unwrap();
    assert_eq!(generation, 12);
    assert!(!lineage.is_same_publication(&derived_lineage));
    assert!(lineage.account().is_same_account(derived_lineage.account()));
    drop((lineage, storage, finished.snapshot));
    assert_eq!(*shared.as_ref(), 37);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(derived_lineage);
    assert_eq!(*shared.as_ref(), 37);
    drop(shared);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn derived_output_rejects_another_publication_on_the_same_account_before_the_body() {
    let (factory, mut source, _, _, _) = operation(OperationControl::default());
    let origin = source
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok(execution.origin())
        })
        .unwrap();
    let finished = source
        .finish_output(Some((origin, ())), None, progress(), || Ok(1))
        .unwrap();
    let (_, _, lineage) = finished.output.unwrap();
    drop(finished.snapshot);
    let mut sibling = derived_operation(&lineage, OperationControl::default());
    let origin = sibling
        .with_output_execution_from::<_, StoreRuntimeError<TestDimension>>(&lineage, |execution| {
            Ok(execution.origin())
        })
        .unwrap();
    let finished = sibling
        .finish_output(Some((origin, ())), None, progress(), || Ok(2))
        .unwrap();
    let (_, _, sibling_lineage) = finished.output.unwrap();
    drop(finished.snapshot);
    let mut derived = derived_operation(&lineage, OperationControl::default());
    let before = derived.account().snapshot();
    let mut called = false;
    let result = derived.with_output_execution_from::<_, StoreRuntimeError<TestDimension>>(
        &sibling_lineage,
        |_| {
            called = true;
            Ok(())
        },
    );
    assert_eq!(result, Err(StoreRuntimeError::OwnershipUnverified));
    assert!(!called);
    assert_eq!(derived.account().snapshot(), before);
    let finished = derived.finish_without_output(None, progress()).unwrap();
    assert!(finished.output.is_none());
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    drop((lineage, sibling_lineage, finished));
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn output_required_completion_still_rejects_a_missing_candidate_without_generation() {
    let (factory, operation, _, _, _) = operation(OperationControl::default());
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
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn no_output_success_settles_action_work_and_retains_only_the_admitted_snapshot() {
    let (factory, mut operation, _, _, work) = operation(OperationControl::default());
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
    let work = finished.snapshot.as_ref().dimension(work).unwrap();
    assert_eq!(work.attempted(), initial.attempted() + 1);
    assert_eq!(work.consumed(), initial.consumed() + 1);
    assert_eq!(work.committed(), 0);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn no_output_rejects_an_unfinished_action_and_a_swallowed_body_error() {
    for pending in [false, true] {
        let (factory, mut operation, _, _, _) = operation(OperationControl::default());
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
        drop(finished);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn no_output_preserves_a_swallowed_ledger_cause_over_requested_and_final_control() {
    let cancellation = crate::CancellationToken::new();
    let (factory, mut operation, _, _, work) =
        operation(OperationControl::default().with_cancellation(cancellation.clone()));
    let result =
        operation.with_action_execution::<_, StoreRuntimeError<TestDimension>>(|actions| {
            assert!(matches!(
                actions.tighten_dimension_policy(work, DimensionPolicy::counter(0, 0, 0)),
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
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn no_output_keeps_requested_failure_provisional_until_final_control() {
    for cancelled in [false, true] {
        let observed = Arc::new(AtomicUsize::new(0));
        let observer_calls = Arc::clone(&observed);
        let (factory, operation, _, _, _) = operation(
            OperationControl::default().with_progress_observer(move |_| {
                observer_calls.fetch_add(1, Ordering::Relaxed);
                if cancelled {
                    crate::ProgressDecision::Cancel
                } else {
                    crate::ProgressDecision::Continue
                }
            }),
        );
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
        drop(finished);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}
