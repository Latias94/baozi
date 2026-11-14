use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOperation, TestOwner, TestProgress, TestUnit, direct_limits,
    direct_operation, execution_policy, test_final_progress, test_keys,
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
            ))
        })
        .map_err(StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime)
}

#[test]
fn direct_typed_success_retains_the_real_payload_and_literal_work_snapshot() {
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(OperationControl::default(), 32);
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
    let (storage, generation) = finished.output.unwrap();
    assert_eq!(generation, 7);
    assert_eq!(storage.as_ref().values, [11, 17, 23]);
    drop(finished.snapshot);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(storage);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn returned_typed_build_error_stops_later_work_without_an_exit_poll() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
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
}

#[test]
fn returned_build_rejection_can_retain_failure_storage_without_resuming_execution() {
    for cancel in [false, true] {
        let token = CancellationToken::new();
        let (mut operation, keys) = direct_operation(
            OperationControl::default().with_cancellation(token.clone()),
            32,
        );
        let error =
            operation.with_output_execution::<(), StoreRuntimeError<TestDimension>>(|execution| {
                execution.run_unit(|| ())?;
                Err(StoreRuntimeError::SuccessOutcomeRejected)
            });
        assert_eq!(error, Err(StoreRuntimeError::SuccessOutcomeRejected));
        operation.record_requested_failure(73);
        let before = operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.dimension)
            .unwrap()
            .current_live_bytes();
        if cancel {
            token.cancel();
        }
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let result = operation
            .with_failure_storage(&boundary, |mut storage| storage.reserve(keys.dimension, 17))
            .unwrap();
        if cancel {
            assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
        } else {
            let reservation = result.unwrap();
            assert_eq!(
                operation
                    .raw
                    .as_ref()
                    .unwrap()
                    .dimension(keys.dimension)
                    .unwrap()
                    .current_live_bytes(),
                before + 17,
            );
            reservation.release_storage(());
        }
        assert_eq!(
            operation
                .raw
                .as_ref()
                .unwrap()
                .dimension(keys.dimension)
                .unwrap()
                .current_live_bytes(),
            before,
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
    }
}

#[test]
fn final_cancellation_drops_the_real_candidate_before_any_generation_callback() {
    let drops = Arc::new(AtomicUsize::new(0));
    let token = CancellationToken::new();
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(token.clone()),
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
}

#[test]
fn generation_rejection_releases_the_real_candidate_and_retains_its_work() {
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(OperationControl::default(), 32);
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
}

#[test]
fn generation_panic_unwinds_the_candidate_and_keeps_its_shared_source_usable() {
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut source, keys) = direct_operation(OperationControl::default(), 32);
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
    let (storage, _) = source.output.unwrap();
    drop(source.snapshot);
    let (mut target, _) = direct_operation(OperationControl::default(), 32);
    let (candidate, origin) = target
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let probe = target.raw.as_ref().unwrap().test_shared_probe();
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
    assert!(!probe.is_available());
    assert_eq!(storage.as_ref().values, [11, 17, 23]);
    let (mut sibling, _) = direct_operation(OperationControl::default(), 32);
    let before_share = sibling
        .raw
        .as_ref()
        .unwrap()
        .dimension(keys.retained_dimension);
    let (shared, origin) = sibling
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            Ok((execution.try_share_storage(&storage)?, execution.origin()))
        })
        .unwrap();
    assert_eq!(
        sibling
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension),
        before_share
    );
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
    drop(storage);
    assert_eq!(drops.load(Ordering::SeqCst), 2);
}

#[test]
fn foreign_candidate_is_rejected_between_invocations_with_identical_labels() {
    let drops = Arc::new(AtomicUsize::new(0));
    let (mut source, keys) = direct_operation(OperationControl::default(), 32);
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
    let (storage, _) = source.output.unwrap();
    let (target, _) = direct_operation(OperationControl::default(), 32);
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
}

#[test]
fn shared_typed_owner_survives_the_source_result_and_snapshot() {
    for target_snapshot_first in [false, true] {
        let drops = Arc::new(AtomicUsize::new(0));
        let (mut operation, _) = direct_operation(OperationControl::default(), 32);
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
        let (storage, _) = source.output.unwrap();
        let (mut target, keys) = direct_operation(OperationControl::default(), 32);
        let (shared, origin) = target
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                Ok((execution.try_share_storage(&storage)?, execution.origin()))
            })
            .unwrap();
        assert!(std::ptr::eq(storage.as_ref(), shared.as_ref()));
        let finished = target
            .finish_output(Some((origin, shared)), None, test_final_progress(), || {
                Ok(8)
            })
            .unwrap();
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        let (shared, generation) = finished.output.unwrap();
        assert_eq!(generation, 8);
        drop((source.snapshot, storage));
        assert_eq!(shared.as_ref().values, [11, 17, 23]);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        if target_snapshot_first {
            drop(finished.snapshot);
            assert_eq!(drops.load(Ordering::SeqCst), 0);
            drop(shared);
        } else {
            drop(shared);
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            let work = finished
                .snapshot
                .as_ref()
                .dimension(keys.work_dimension)
                .unwrap();
            assert_eq!((work.attempted(), work.consumed()), (0, 0));
            drop(finished.snapshot);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn conservative_copy_cost_counts_one_action_and_ordinary_scratch_can_grow() {
    let (mut operation, keys) = direct_operation(OperationControl::default(), 32);
    operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            for _ in 0..3 {
                assert_eq!(execution.run_copy(256, || 17)?, 17);
            }
            let scratch = execution.reserve(4)?;
            execution.validate_live_owner(&scratch)?;
            drop(scratch);
            Ok(())
        })
        .unwrap();
    operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|context| {
            let observation = context.storage_observation(keys.dimension)?;
            let baseline = observation.live_bytes(context);
            let mut scratch = context.ordinary_storage().reserve(keys.dimension, 4)?;
            context.services().validate_live_owner(&scratch)?;
            context.services().resize(&mut scratch, 128)?;
            assert_eq!(observation.live_bytes(context), baseline + 128);
            drop(scratch);
            assert_eq!(observation.live_bytes(context), baseline);
            Ok(())
        })
        .unwrap();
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
}

#[test]
fn validation_start_progress_preserves_observer_cancellation_without_charging_work() {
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
    let (mut operation, keys) = direct_operation(control, 32);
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
}

#[test]
fn actual_capacity_releases_headroom_before_the_next_storage_admission() {
    let (mut operation, keys) = direct_operation(OperationControl::default(), 32);
    let header = SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap();
    let limit = 2 * header + 4;
    operation
        .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|context| {
            context.tighten_dimension_policy(
                keys.retained_dimension,
                DimensionPolicy::reservable_bytes(0, 0, limit),
            )
        })
        .unwrap();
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
                    Ok((values, bytes))
                })
                .map_err(StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime)
        })
        .unwrap();
    assert_eq!(
        operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        header + 3
    );
    let second = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            let capacity = CapacityPlan::for_type::<u8>(0, 0, 1).unwrap();
            execution
                .try_retain_storage([capacity], 1, 0, |control| {
                    let values = control.run_unit(|| vec![9_u8])?;
                    let bytes = capacity.finish(0, values.capacity()).unwrap();
                    Ok((values, bytes))
                })
                .map_err(StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime)
        })
        .unwrap();
    assert_eq!(
        operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        limit
    );
    assert_eq!(first.as_ref(), &[1, 2, 3]);
    assert_eq!(second.as_ref(), &[9]);
    drop((first, second));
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
    let retained = finished
        .snapshot
        .as_ref()
        .dimension(keys.retained_dimension)
        .unwrap();
    assert_eq!(retained.peak_live_bytes(), limit);
}

#[test]
fn invalid_actual_backing_bytes_release_the_original_payload_and_admission() {
    for bytes in [2, u64::MAX] {
        let drops = Arc::new(AtomicUsize::new(0));
        let (mut operation, keys) = direct_operation(OperationControl::default(), 32);
        let before = operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes();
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
                            ))
                        },
                    )
                    .map_err(
                        StoreOutputStorageBuildError::<Infallible, TestDimension>::into_runtime,
                    )
            });
        let expected = if bytes == u64::MAX {
            StoreRuntimeError::AccountingOverflow
        } else {
            StoreRuntimeError::ConstructionInvariantUnverified
        };
        assert_eq!(rejected.err(), Some(expected));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(
            operation
                .raw
                .as_ref()
                .unwrap()
                .dimension(keys.retained_dimension)
                .unwrap()
                .current_live_bytes(),
            before
        );
    }
}

#[test]
fn retained_names_charge_semantic_bytes_once_and_unconfigured_dimension_skips() {
    for configured in [false, true] {
        let keys = test_keys();
        let mut policy = execution_policy(keys);
        policy.semantic_bytes_dimension = configured.then_some(keys.work_dimension);
        let mut operation =
            TestOperation::try_new(OperationControl::default(), direct_limits(32), policy).unwrap();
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
                        Ok((name, bytes))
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
    }
}

#[test]
fn retained_names_budget_rejects_before_storage_admission_and_prepare() {
    let keys = test_keys();
    let mut policy = execution_policy(keys);
    policy.semantic_bytes_dimension = Some(keys.work_dimension);
    let mut operation =
        TestOperation::try_new(OperationControl::default(), direct_limits(3), policy).unwrap();
    let before = operation
        .raw
        .as_ref()
        .unwrap()
        .dimension(keys.retained_dimension);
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
                        Ok((name, bytes))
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
    assert_eq!(
        operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension),
        before
    );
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
}
