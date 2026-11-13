use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOperation, TestOwner, TestProgress, TestUnit, direct_limits,
    direct_operation, execution_policy, test_account, test_factory, test_final_progress, test_keys,
};
use crate::retained::SharedRetainedStorage;
use crate::{CancellationToken, CapacityPlan};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct PollCounter(Arc<AtomicUsize>);
impl crate::CancellationSignal for PollCounter {
    fn is_cancelled(&self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        false
    }
}

struct Payload {
    values: Vec<u32>,
    drops: Arc<AtomicUsize>,
}
impl Drop for Payload {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn build(
    execution: &mut StoreOutputExecution<'_, TestOwner, TestProgress, TestUnit, TestDimension>,
    drops: &Arc<AtomicUsize>,
) -> Result<SharedRetainedStorage<Payload>, StoreRuntimeError<TestDimension>> {
    let capacity = CapacityPlan::for_type::<u32>(0, 0, 3).unwrap();
    execution
        .try_retain_storage([capacity], 3, 0, |control| {
            let mut values = Vec::with_capacity(capacity.envelope_capacity());
            for value in [11, 17, 23] {
                control.run_unit(|| values.push(value))?;
            }
            let bytes = capacity.finish(0, values.capacity()).unwrap();
            Ok((
                Payload {
                    values,
                    drops: Arc::clone(drops),
                },
                bytes,
                u64::from(bytes != 0),
            ))
        })
        .map_err(StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime)
}

#[test]
fn direct_typed_success_retains_the_real_payload_and_literal_work_snapshot() {
    let factory = test_factory();
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) =
        direct_operation(OperationControl::default(), test_account(&factory), 32);
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let finished = operation
        .finish_output(Some((origin, storage)), None, test_final_progress(), || {
            Ok(7)
        })
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.control_cause, None);
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (3, 3));
    let (storage, generation, lineage) = finished.output.unwrap();
    assert_eq!(generation, 7);
    assert_eq!(storage.as_ref().values, [11, 17, 23]);
    assert!(lineage.account().snapshot().live_retained_bytes() > 0);
    drop((finished.snapshot, lineage));
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(storage);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn returned_typed_build_error_stops_later_work_without_an_exit_poll() {
    let factory = test_factory();
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
        test_account(&factory),
        32,
    );
    let mut before_return = 0;
    let error = operation
        .with_output_execution::<(), StoreRuntimeError<TestDimension>>(|execution| {
            execution.run_unit(|| ())?;
            before_return = polls.load(Ordering::SeqCst);
            Err(StoreRuntimeError::SuccessOutcomeRejected)
        })
        .unwrap_err();
    assert_eq!(error, StoreRuntimeError::SuccessOutcomeRejected);
    assert_eq!(polls.load(Ordering::SeqCst), before_return);
    assert!(matches!(
        operation.check_execution_running(),
        Err(StoreRuntimeError::ExecutionStopped)
    ));
    let mut entered = false;
    assert!(matches!(
        operation.with_output_execution::<(), StoreRuntimeError<TestDimension>>(|_| {
            entered = true;
            Ok(())
        }),
        Err(StoreRuntimeError::ExecutionStopped)
    ));
    assert!(!entered);
    assert_eq!(polls.load(Ordering::SeqCst), before_return);
    let finished = operation
        .finish_without_output(Some(61), test_final_progress())
        .unwrap();
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (1, 1));
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(_)
    ));
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn returned_build_rejection_can_retain_failure_storage_without_resuming_execution() {
    for cancel in [false, true] {
        let factory = test_factory();
        let token = CancellationToken::new();
        let (mut operation, keys) = direct_operation(
            OperationControl::default().with_cancellation(token.clone()),
            test_account(&factory),
            32,
        );
        let error =
            operation.with_output_execution::<(), StoreRuntimeError<TestDimension>>(|execution| {
                execution.run_unit(|| ())?;
                Err(StoreRuntimeError::SuccessOutcomeRejected)
            });
        assert_eq!(error, Err(StoreRuntimeError::SuccessOutcomeRejected));
        operation.record_requested_failure(73);
        let before = operation.account().snapshot();
        if cancel {
            token.cancel();
        }
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let result = operation
            .with_failure_storage(&boundary, |mut storage| {
                storage.reserve(keys.dimension, 17, 1)
            })
            .unwrap();
        if cancel {
            assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
        } else {
            let reservation = result.unwrap();
            assert_eq!(
                operation.account().snapshot().live_retained_bytes(),
                before.live_retained_bytes() + 17,
            );
            reservation.release_storage(());
        }
        assert_eq!(
            operation.account().snapshot().live_retained_bytes(),
            before.live_retained_bytes(),
        );
        let mut resumed = false;
        assert!(
            operation
                .with_output_execution::<(), StoreRuntimeError<TestDimension>>(|_| {
                    resumed = true;
                    Ok(())
                })
                .is_err()
        );
        assert!(!resumed);
        let finished = operation
            .finish_without_output(Some(73), test_final_progress())
            .unwrap();
        let StoreTerminalCause::Failure(cause) = finished.terminal_cause else {
            panic!("failed execution cannot publish success");
        };
        if cancel {
            assert_eq!(cause.class(), crate::StorePreparationFailureClass::Control);
        } else {
            assert_eq!(
                cause.class(),
                crate::StorePreparationFailureClass::Requested
            );
            assert_eq!(cause.code(), 73);
        }
        let work = finished
            .snapshot
            .as_ref()
            .dimension(keys.work_dimension)
            .unwrap();
        assert_eq!((work.attempted(), work.consumed()), (1, 1));
        assert!(finished.output.is_none());
        drop(finished);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn final_cancellation_drops_the_real_candidate_before_any_generation_callback() {
    let factory = test_factory();
    let drops = Arc::new(AtomicUsize::new(0));
    let token = CancellationToken::new();
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(token.clone()),
        test_account(&factory),
        32,
    );
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    token.cancel();
    let finished = operation
        .finish_output(
            Some((origin, storage)),
            None,
            test_final_progress(),
            || -> Result<u64, u32> { panic!("cancelled candidate cannot reserve a generation") },
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.control_cause,
        Some(ControlCause::Cancelled { .. })
    ));
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Control)
    );
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (3, 3));
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn generation_rejection_releases_the_real_candidate_and_retains_its_work() {
    let factory = test_factory();
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) =
        direct_operation(OperationControl::default(), test_account(&factory), 32);
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let finished = operation
        .finish_output(Some((origin, storage)), None, test_final_progress(), || {
            Err::<u64, _>(97)
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Requested && cause.code() == 97)
    );
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (3, 3));
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn generation_panic_unwinds_the_candidate_and_keeps_its_source_account_usable() {
    let factory = test_factory();
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut source, keys) =
        direct_operation(OperationControl::default(), test_account(&factory), 32);
    let (storage, origin) = source
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let source = source
        .finish_output(Some((origin, storage)), None, test_final_progress(), || {
            Ok(7)
        })
        .unwrap();
    let (storage, _, lineage) = source.output.unwrap();
    drop(source.snapshot);
    let baseline = lineage.account().snapshot();
    let mut target = TestOperation::try_new_derived(
        OperationControl::default(),
        direct_limits(32),
        &lineage,
        execution_policy(keys),
    )
    .unwrap();
    let (candidate, origin) = target
        .with_output_execution_from::<_, StoreRuntimeError<TestDimension>>(&lineage, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        target.finish_output(
            Some((origin, candidate)),
            None,
            test_final_progress(),
            || -> Result<u64, u32> { std::panic::panic_any(97_u32) },
        )
    }));
    let panic = result
        .err()
        .expect("the original generation panic must unwind");
    assert_eq!(panic.downcast_ref::<u32>(), Some(&97));
    drop(panic);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(storage.as_ref().values, [11, 17, 23]);
    let after = lineage.account().snapshot();
    assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    let mut sibling = TestOperation::try_new_derived(
        OperationControl::default(),
        direct_limits(32),
        &lineage,
        execution_policy(keys),
    )
    .unwrap();
    assert!(sibling.account().is_same_account(lineage.account()));
    let before_share = sibling.account().snapshot();
    let (shared, origin) = sibling
        .with_output_execution_from::<_, StoreRuntimeError<TestDimension>>(&lineage, |execution| {
            Ok((execution.try_share_storage(&storage)?, execution.origin()))
        })
        .unwrap();
    assert_eq!(sibling.account().snapshot(), before_share);
    assert!(std::ptr::eq(storage.as_ref(), shared.as_ref()));
    let finished = sibling
        .finish_output(Some((origin, shared)), None, test_final_progress(), || {
            Ok(8)
        })
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.control_cause, None);
    assert!(finished.output.is_some());
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (0, 0));
    drop(finished);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    drop((storage, lineage));
    assert_eq!(drops.load(Ordering::SeqCst), 2);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn foreign_candidate_is_rejected_on_the_same_account_with_identical_labels() {
    let factory = test_factory();
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut source, keys) =
        direct_operation(OperationControl::default(), test_account(&factory), 32);
    let (storage, origin, foreign_origin) = source
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((
                build(execution, &drops)?,
                execution.origin(),
                execution.origin(),
            ))
        })
        .unwrap();
    let source = source
        .finish_output(Some((origin, storage)), None, test_final_progress(), || {
            Ok(7)
        })
        .unwrap();
    let (storage, _, lineage) = source.output.unwrap();
    let target = TestOperation::try_new_derived(
        OperationControl::default(),
        direct_limits(32),
        &lineage,
        execution_policy(keys),
    )
    .unwrap();
    assert!(target.account().is_same_account(lineage.account()));
    let generations = AtomicUsize::new(0);
    let finished = target
        .finish_output(
            Some((foreign_origin, storage)),
            None,
            test_final_progress(),
            || {
                generations.fetch_add(1, Ordering::SeqCst);
                Ok(8)
            },
        )
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(generations.load(Ordering::SeqCst), 0);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(finished.control_cause, None);
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    let source_work = source
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    let target_work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((source_work.attempted(), source_work.consumed()), (3, 3));
    assert_eq!((target_work.attempted(), target_work.consumed()), (0, 0));
    drop((source.snapshot, lineage));
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn shared_typed_owner_survives_the_source_result_lineage_and_snapshot() {
    for target_snapshot_first in [false, true] {
        let factory = test_factory();
        let drops = Arc::new(AtomicUsize::new(0));
        let (mut operation, _) =
            direct_operation(OperationControl::default(), test_account(&factory), 32);
        let (storage, origin) = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                Ok((build(execution, &drops)?, execution.origin()))
            })
            .unwrap();
        let source = operation
            .finish_output(Some((origin, storage)), None, test_final_progress(), || {
                Ok(7)
            })
            .unwrap();
        let (storage, _, lineage) = source.output.unwrap();
        let keys = test_keys();
        let mut target = TestOperation::try_new_derived(
            OperationControl::default(),
            direct_limits(32),
            &lineage,
            execution_policy(keys),
        )
        .unwrap();
        assert!(target.account().is_same_account(lineage.account()));
        let (shared, origin) = target
            .with_output_execution_from::<_, StoreRuntimeError<TestDimension>>(
                &lineage,
                |execution| Ok((execution.try_share_storage(&storage)?, execution.origin())),
            )
            .unwrap();
        let finished = target
            .finish_output(Some((origin, shared)), None, test_final_progress(), || {
                Ok(8)
            })
            .unwrap();
        let (shared, _, target_lineage) = finished.output.unwrap();
        assert!(!target_lineage.is_same_publication(&lineage));
        drop((source.snapshot, storage, lineage));
        assert_eq!(shared.as_ref().values, [11, 17, 23]);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(target_lineage);
        if target_snapshot_first {
            drop(finished.snapshot);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            drop(shared);
        } else {
            drop(shared);
            assert_eq!(factory.snapshot().live_accounts(), 1);
            drop(finished.snapshot);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn conservative_copy_cost_counts_one_action_and_scratch_can_grow() {
    let factory = test_factory();
    let (mut operation, keys) =
        direct_operation(OperationControl::default(), test_account(&factory), 32);
    let baseline = operation.account().snapshot();
    operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            for _ in 0..3 {
                assert_eq!(execution.run_copy(256, || 17)?, 17);
            }
            let mut scratch = execution.reserve(4, 0)?;
            execution.validate_live_owner(&scratch)?;
            execution.resize(&mut scratch, 128)?;
            drop(scratch);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        operation.account().snapshot().live_retained_bytes(),
        baseline.live_retained_bytes()
    );
    let finished = operation
        .finish_without_output(None, test_final_progress())
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (3, 3));
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn validation_start_progress_preserves_observer_cancellation_without_charging_work() {
    let factory = test_factory();
    let events = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&events);
    let control = OperationControl::default().with_progress_observer(
        move |event: crate::ProgressEvent<TestProgress, TestUnit>| {
            assert_eq!(event.phase(), TestProgress::Build);
            assert_eq!(event.unit(), TestUnit::Items);
            assert_eq!(event.completed(), 0);
            assert_eq!(event.total(), Some(3));
            observed.fetch_add(1, Ordering::SeqCst);
            crate::ProgressDecision::Cancel
        },
    );
    let (mut operation, keys) = direct_operation(control, test_account(&factory), 32);
    let mut executed = false;
    let rejected =
        operation.with_output_execution::<(), StoreRuntimeError<TestDimension>>(|execution| {
            let cause = execution
                .report_progress(TestProgress::Build, TestUnit::Items, 0, Some(3))
                .unwrap_err();
            assert!(matches!(
                cause.control_cause(),
                Some(ControlCause::Cancelled { .. })
            ));
            assert_eq!(execution.run_unit(|| executed = true).unwrap_err(), cause);
            Err(cause.into())
        });
    assert!(matches!(rejected, Err(StoreRuntimeError::Control(_))));
    assert!(!executed);
    assert_eq!(events.load(Ordering::SeqCst), 1);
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

#[test]
fn actual_capacity_releases_headroom_before_the_next_physical_admission() {
    let factory = test_factory();
    let baseline = {
        let (operation, _) =
            direct_operation(OperationControl::default(), test_account(&factory), 32);
        let baseline = operation.account().snapshot();
        drop(operation);
        assert_eq!(factory.snapshot().live_accounts(), 0);
        baseline
    };
    let header = SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap();
    let limit = baseline.live_retained_bytes() + 2 * header + 4;
    let account = factory
        .try_create_account(
            crate::PhysicalStorageAccountLimits::new(
                limit,
                baseline.live_retained_allocations() + 4,
            )
            .unwrap(),
        )
        .unwrap();
    let (mut operation, keys) = direct_operation(OperationControl::default(), account, 32);
    let logical_baseline = operation
        .raw
        .as_ref()
        .unwrap()
        .dimension(keys.retained_dimension)
        .unwrap()
        .current_live_bytes();
    let first = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
            execution
                .try_retain_storage([capacity], 3, 0, |control| {
                    let mut values = Vec::with_capacity(capacity.desired_capacity());
                    for value in [1, 2, 3] {
                        control.run_unit(|| values.push(value))?;
                    }
                    assert!(values.capacity() < capacity.envelope_capacity());
                    let bytes = capacity.finish(0, values.capacity()).unwrap();
                    Ok((values, bytes, u64::from(bytes != 0)))
                })
                .map_err(StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime)
        })
        .unwrap();
    assert_eq!(
        operation.account().snapshot().live_retained_bytes(),
        baseline.live_retained_bytes() + header + 3
    );
    assert_eq!(
        operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        logical_baseline + header + 3
    );
    let second = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let capacity = CapacityPlan::for_type::<u8>(0, 0, 1).unwrap();
            execution
                .try_retain_storage([capacity], 1, 0, |control| {
                    let values = control.run_unit(|| vec![9_u8])?;
                    let bytes = capacity.finish(0, values.capacity()).unwrap();
                    Ok((values, bytes, u64::from(bytes != 0)))
                })
                .map_err(StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime)
        })
        .unwrap();
    assert_eq!(operation.account().snapshot().live_retained_bytes(), limit);
    assert_eq!(first.as_ref(), &[1, 2, 3]);
    assert_eq!(second.as_ref(), &[9]);
    drop((first, second, operation));
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn invalid_actual_backing_facts_release_the_original_payload_and_admission() {
    for (bytes, allocations) in [(2, 1), (1, 2), (1, u64::MAX), (u64::MAX, 1), (1, 0)] {
        let factory = test_factory();
        let drops = Arc::new(AtomicUsize::new(0));
        let (mut operation, _) =
            direct_operation(OperationControl::default(), test_account(&factory), 32);
        let before = operation.account().snapshot();
        let rejected =
            operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution
                    .try_retain_storage(
                        [CapacityPlan::for_type::<u8>(0, 0, 1).unwrap()],
                        0,
                        0,
                        |_| {
                            Ok((
                                Payload {
                                    values: Vec::new(),
                                    drops: Arc::clone(&drops),
                                },
                                bytes,
                                allocations,
                            ))
                        },
                    )
                    .map_err(
                        StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime,
                    )
            });
        assert!(matches!(
            rejected,
            Err(StoreRuntimeError::ConstructionInvariantUnverified)
                | Err(StoreRuntimeError::AccountingOverflow)
        ));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        let after = operation.account().snapshot();
        assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            before.live_retained_allocations()
        );
        drop(operation);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn retained_names_charge_semantic_bytes_once_and_unconfigured_dimension_skips() {
    for configured in [false, true] {
        let factory = test_factory();
        let keys = test_keys();
        let mut policy = execution_policy(keys);
        policy.semantic_bytes_dimension = configured.then_some(keys.work_dimension);
        let mut operation = TestOperation::try_new(
            OperationControl::default(),
            direct_limits(32),
            test_account(&factory),
            policy,
        )
        .unwrap();
        let storage = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let capacity = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
                execution
                    .try_retain_storage([capacity], 4, 4, |control| {
                        let mut name = Vec::with_capacity(capacity.envelope_capacity());
                        for byte in *b"name" {
                            control.run_string_unit(|| name.push(byte))?;
                        }
                        let bytes = capacity.finish(0, name.capacity()).unwrap();
                        Ok((name, bytes, u64::from(bytes != 0)))
                    })
                    .map_err(
                        StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime,
                    )
            })
            .unwrap();
        assert_eq!(storage.as_ref(), b"name");
        drop(storage);
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        let work = finished
            .snapshot
            .as_ref()
            .dimension(keys.work_dimension)
            .unwrap();
        let expected = if configured { 8 } else { 4 };
        assert_eq!((work.attempted(), work.consumed()), (expected, expected));
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        drop(finished);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn retained_names_budget_rejects_before_physical_admission_and_prepare() {
    let factory = test_factory();
    let keys = test_keys();
    let mut policy = execution_policy(keys);
    policy.semantic_bytes_dimension = Some(keys.work_dimension);
    let mut operation = TestOperation::try_new(
        OperationControl::default(),
        direct_limits(3),
        test_account(&factory),
        policy,
    )
    .unwrap();
    let before = operation.account().snapshot();
    let mut prepared = false;
    let rejected =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let capacity = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
            execution
                .try_retain_storage_prepared(
                    [capacity],
                    4,
                    4,
                    |_| {
                        prepared = true;
                        Ok(())
                    },
                    |(), control| {
                        let mut name = Vec::with_capacity(capacity.envelope_capacity());
                        for byte in *b"name" {
                            control.run_string_unit(|| name.push(byte))?;
                        }
                        let bytes = capacity.finish(0, name.capacity()).unwrap();
                        Ok((name, bytes, u64::from(bytes != 0)))
                    },
                )
                .map_err(StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime)
        });
    assert!(
        matches!(rejected, Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
        class: crate::CounterClass::Attempted, dimension, value: 4, limit: 3,
    })) if dimension == TestDimension::Work)
    );
    assert!(!prepared);
    assert_eq!(operation.account().snapshot(), before);
    let finished = operation
        .finish_without_output(None, test_final_progress())
        .unwrap();
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (4, 0));
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Ledger)
    );
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
