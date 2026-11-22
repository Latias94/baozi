use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOperation, TestOwner, TestProgress, TestUnit, direct_operation,
    execution_policy, test_final_progress, test_keys,
};
use crate::ledger::LedgerTestProbe;
use crate::{
    CancellationToken, ControlCause, CounterClass, DimensionPolicy, LedgerLimits, OperationControl,
    StorePreparationFailureClass, StoreTerminalCause,
};
use std::convert::Infallible;
use std::mem::size_of;
use std::sync::{Arc as StdArc, Mutex};

type Execution<'op> = StoreOutputExecution<'op, TestOwner, TestProgress, TestUnit, TestDimension>;
type RuntimeError = StoreRuntimeError<TestDimension>;
type BuildError = StoreOutputStorageBuildError<u8, TestDimension>;
type DropLog = StdArc<Mutex<Vec<(u8, u64)>>>;

fn ledger_probe(execution: &Execution<'_>) -> LedgerTestProbe {
    execution
        .actions
        .context
        .parts
        .ordinary
        .storage
        .test_shared_probe()
        .expect("real storage admission has issued a shared ledger")
}

fn scratch_vec<T>(
    execution: &mut Execution<'_>,
    count: usize,
) -> Result<(Vec<T>, RetainedStoreReservation<TestOwner, TestDimension>), RuntimeError> {
    scratch_vec_with_classification(execution, count, true)
}

fn scratch_vec_with_classification<T>(
    execution: &mut Execution<'_>,
    count: usize,
    retained: bool,
) -> Result<(Vec<T>, RetainedStoreReservation<TestOwner, TestDimension>), RuntimeError> {
    let plan = CapacityPlan::for_type::<T>(0, 0, count)
        .map_err(|cause| RuntimeError::Plan(cause.into()))?;
    let bytes = plan.envelope_delta_bytes();
    let mut reservation = if retained {
        execution
            .actions
            .reserve_retained(execution.policy.scratch_dimension, bytes)?
    } else {
        execution.reserve(bytes)?
    };
    let mut values = Vec::new();
    values
        .try_reserve_exact(plan.allocator_additional())
        .map_err(|_| RuntimeError::AllocationFailed)?;
    let actual = plan
        .finish(0, values.capacity())
        .map_err(|cause| RuntimeError::Plan(cause.into()))?;
    execution.actions.resize(&mut reservation, actual)?;
    Ok((values, reservation))
}

struct Payload {
    tag: u8,
    bytes: Vec<u8>,
    ledger: LedgerTestProbe,
    drops: DropLog,
}

impl Drop for Payload {
    fn drop(&mut self) {
        let live = self.ledger.current_live_bytes();
        self.drops.lock().unwrap().push((self.tag, live));
    }
}

#[test]
fn failed_shared_header_drops_the_complete_value_before_the_root_refund() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 1);
    let drops = DropLog::default();
    crate::retained::fail_next_final_owner_allocation();
    let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
        let mut source = scratch_vec::<u8>(execution, 4)?;
        execution.run_unit(|| source.0.extend_from_slice(&[11, 17]))?;
        let source = source.1.bind_storage(source.0);
        execution.with_output_storage::<_, RuntimeError>(|storage| {
            let field = storage
                .build_shared::<_, Infallible, 0>([], 0, |storage| {
                    let ledger = ledger_probe(storage.execution());
                    let bytes = storage.adopt_scratch_vec(source)?;
                    let value = Payload {
                        tag: 9,
                        bytes,
                        ledger,
                        drops: StdArc::clone(&drops),
                    };
                    Ok((value, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime);
            assert!(matches!(field, Err(RuntimeError::AllocationFailed)));
            Ok(())
        })
    });
    assert!(matches!(result, Err(RuntimeError::AllocationFailed)));
    let ledger = operation.test_shared_probe();
    let observed = drops.lock().unwrap();
    assert_eq!(
        observed.as_slice(),
        &[(
            9,
            SharedOutputStorage::<Payload>::header_bytes().unwrap() + 4
        )]
    );
    assert_eq!(ledger.current_live_bytes(), 0);
    assert_eq!(ledger.active_reservations(), 0);
    drop(observed);
    let finished = operation
        .finish_without_output(Some(9), test_final_progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
    ));
    assert_eq!(finished.resources.attempted_work(), 1);
    assert_eq!(finished.resources.consumed_work(), 1);
}

#[test]
fn adopted_scratch_preserves_pointer_and_fits_the_exact_aggregate_limit() {
    for retained in [false, true] {
        let keys = test_keys();
        let backing = 4 * size_of::<[f32; 3]>() as u64;
        let total = backing + SharedOutputStorage::<Vec<f32>>::header_bytes().unwrap();
        let limits = LedgerLimits::new(
            total,
            &[
                (
                    TestDimension::ScratchBytes,
                    DimensionPolicy::reservable_bytes(0, 0, total),
                ),
                (
                    TestDimension::RetainedBytes,
                    DimensionPolicy::reservable_bytes(0, 0, total),
                ),
                (TestDimension::Work, DimensionPolicy::counter(1, 1)),
            ],
        )
        .unwrap();
        let mut operation =
            TestOperation::try_new(OperationControl::default(), limits, execution_policy(keys))
                .unwrap();
        let (root, origin, address) = operation
            .with_output_execution::<_, RuntimeError>(|execution| {
                let mut source =
                    scratch_vec_with_classification::<[f32; 3]>(execution, 4, retained)?;
                execution.run_unit(|| source.0.extend_from_slice(&[[1.0, -0.0, 0.0]; 4]))?;
                let address = source.0.as_ptr().cast::<f32>();
                let source = source.1.bind_storage(source.0);
                let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                    storage
                        .build_shared::<_, Infallible, 0>([], 0, |storage| {
                            let ledger = ledger_probe(storage.execution());
                            assert_eq!(ledger.current_live_bytes(), total);
                            assert_eq!(ledger.active_reservations(), 2);
                            let values = storage.adopt_scratch_vec(source)?;
                            assert_eq!(values.as_ptr().cast::<f32>(), address);
                            assert_eq!(ledger.current_live_bytes(), total);
                            assert_eq!(ledger.active_reservations(), 1);
                            assert_eq!(storage.execution().consumed_work()?, 1);
                            Ok((values.into_flattened(), 0))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime)
                })?;
                Ok((root, execution.origin(), address))
            })
            .unwrap();
        assert_eq!(root.as_ref().as_ref().as_ptr(), address);
        assert_eq!(root.as_ref().as_ref().capacity(), 12);
        assert_eq!(
            root.as_ref().as_ref().as_slice(),
            [[1.0, -0.0, 0.0]; 4].as_flattened()
        );
        assert_eq!(root.as_ref().as_ref()[1].to_bits(), (-0.0_f32).to_bits());
        assert_eq!(
            operation
                .dimension(keys.dimension)
                .unwrap()
                .current_live_bytes(),
            0
        );
        assert_eq!(
            operation
                .dimension(keys.retained_dimension)
                .unwrap()
                .current_live_bytes(),
            total
        );
        let ledger = operation.test_shared_probe();
        assert_eq!(ledger.current_live_bytes(), total);
        assert_eq!(ledger.active_reservations(), 1);
        let finished = operation
            .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(7))
            .unwrap();
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        assert_eq!(finished.resources.peak_live_bytes(), total);
        assert_eq!(finished.resources.peak_staging_bytes(), backing);
        assert_eq!(
            (
                finished.resources.attempted_work(),
                finished.resources.consumed_work()
            ),
            (1, 1)
        );
        assert!(!ledger.is_available());
        let (root, _) = finished.output.unwrap();
        assert_eq!(root.into_inner().as_ref().as_ptr(), address);
    }
}

#[test]
fn first_inline_field_adopts_backing_at_the_exact_aggregate_limit() {
    for retained in [false, true] {
        let keys = test_keys();
        let limits = LedgerLimits::new(
            4,
            &[
                (
                    TestDimension::ScratchBytes,
                    DimensionPolicy::reservable_bytes(0, 0, 4),
                ),
                (
                    TestDimension::RetainedBytes,
                    DimensionPolicy::reservable_bytes(0, 0, 4),
                ),
                (TestDimension::Work, DimensionPolicy::counter(1, 1)),
            ],
        )
        .unwrap();
        let mut operation =
            TestOperation::try_new(OperationControl::default(), limits, execution_policy(keys))
                .unwrap();
        let (root, origin, address) = operation
            .with_output_execution::<_, RuntimeError>(|execution| {
                let mut source = scratch_vec_with_classification::<u8>(execution, 4, retained)?;
                execution.run_unit(|| source.0.extend_from_slice(&[1, 3, 5, 7]))?;
                let address = source.0.as_ptr();
                let source = source.1.bind_storage(source.0);
                let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                    storage
                        .build_inline::<_, Infallible, 0>([], 0, |storage| {
                            let ledger = ledger_probe(storage.execution());
                            assert_eq!(storage.bytes(), 0);
                            assert_eq!(ledger.active_reservations(), 1);
                            let values = storage.adopt_scratch_vec(source)?;
                            assert_eq!(storage.bytes(), 4);
                            assert_eq!(ledger.current_live_bytes(), 4);
                            assert_eq!(ledger.active_reservations(), 1);
                            Ok((values, 0))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime)
                })?;
                Ok((root, execution.origin(), address))
            })
            .unwrap();
        assert_eq!(
            operation
                .dimension(keys.dimension)
                .unwrap()
                .current_live_bytes(),
            0
        );
        let finished = operation
            .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(7))
            .unwrap();
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        assert_eq!(finished.resources.peak_live_bytes(), 4);
        let (root, _) = finished.output.unwrap();
        let values = root.into_inner();
        assert_eq!(values.as_ptr(), address);
        assert_eq!(values, [1, 3, 5, 7]);
    }
}

#[test]
fn adoption_rejects_a_source_outside_scratch_even_with_zero_capacity() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 0);
    let header = SharedOutputStorage::<Vec<u8>>::header_bytes().unwrap();
    let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
        let source = execution
            .actions
            .context
            .reserve_backing(execution.policy.retained_dimension, 0)?
            .bind_storage(Vec::<u8>::new());
        execution.with_output_storage::<_, RuntimeError>(|storage| {
            storage
                .build_shared::<_, Infallible, 0>([], 0, |storage| {
                    let ledger = ledger_probe(storage.execution());
                    assert_eq!(ledger.active_reservations(), 2);
                    let adopted = storage.adopt_scratch_vec(source);
                    assert_eq!(ledger.current_live_bytes(), header);
                    assert_eq!(storage.bytes(), header);
                    assert_eq!(ledger.active_reservations(), 1);
                    Ok((adopted?, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        })
    });
    assert_eq!(
        result.err(),
        Some(RuntimeError::ConstructionInvariantUnverified)
    );
    let ledger = operation.test_shared_probe();
    assert_eq!(ledger.current_live_bytes(), 0);
    assert_eq!(ledger.active_reservations(), 0);
    let finished = operation
        .finish_without_output(None, test_final_progress())
        .unwrap();
    assert_eq!(finished.resources.attempted_work(), 0);
    assert_eq!(finished.resources.consumed_work(), 0);
}

#[test]
fn unallocated_empty_scratch_moves_without_a_fabricated_reservation() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 0);
    let (root, origin) = operation
        .with_output_execution::<_, RuntimeError>(|execution| {
            let source = RetainedStorage::<Vec<u8>>::empty();
            let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_inline::<_, Infallible, 0>([], 0, |storage| {
                        let values = storage.adopt_scratch_vec(source)?;
                        assert_eq!(values.capacity(), 0);
                        assert_eq!(storage.bytes(), 0);
                        assert!(storage.reservation.is_none());
                        Ok((values, 0))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })?;
            Ok((root, execution.origin()))
        })
        .unwrap();
    let finished = operation
        .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(7))
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.resources.peak_live_bytes(), 0);
    assert_eq!(finished.resources.peak_staging_bytes(), 0);
    assert_eq!(finished.resources.attempted_work(), 0);
    assert_eq!(finished.resources.consumed_work(), 0);
    let (root, _) = finished.output.unwrap();
    assert!(root.into_inner().is_empty());
}

#[test]
fn missing_attribution_rejects_real_capacity_even_when_length_is_zero() {
    for count in [0, 2] {
        let (mut operation, _) = direct_operation(OperationControl::default(), 0);
        let mut values = Vec::<u8>::with_capacity(4);
        values.extend_from_slice(&[11, 17][..count]);
        let source = RetainedStorage::new(values, None);
        let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
            execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_shared::<_, Infallible, 0>([], 0, |storage| {
                        Ok((storage.adopt_scratch_vec(source)?, 0))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })
        });
        assert_eq!(
            result.err(),
            Some(RuntimeError::ConstructionInvariantUnverified)
        );
        let ledger = operation.test_shared_probe();
        assert_eq!(ledger.current_live_bytes(), 0);
        assert_eq!(ledger.active_reservations(), 0);
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
    }
}

#[test]
fn attributed_empty_scratch_still_requires_the_original_ledger() {
    let (mut foreign, _) = direct_operation(OperationControl::default(), 0);
    let source = foreign
        .with_output_execution::<_, RuntimeError>(|execution| {
            Ok(execution.reserve(0)?.bind_storage(Vec::<u8>::new()))
        })
        .unwrap();
    let (mut operation, _) = direct_operation(OperationControl::default(), 0);
    let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
        execution.with_output_storage::<_, RuntimeError>(|storage| {
            storage
                .build_shared::<_, Infallible, 0>([], 0, |storage| {
                    Ok((storage.adopt_scratch_vec(source)?, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        })
    });
    assert_eq!(
        result.err(),
        Some(RuntimeError::Ledger(crate::LedgerCause::OwnerMismatch))
    );
    for operation in [operation, foreign] {
        let ledger = operation.test_shared_probe();
        assert_eq!(ledger.current_live_bytes(), 0);
        assert_eq!(ledger.active_reservations(), 0);
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
    }
}

#[test]
fn mismatched_scratch_bytes_drop_before_refund_and_keep_the_first_failure_sticky() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 1);
    let drops = DropLog::default();
    let mut charged = 0;
    let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
        let mut source = scratch_vec::<Payload>(execution, 1)?;
        let spare = scratch_vec::<u8>(execution, 0)?;
        let spare = spare.1.bind_storage(spare.0);
        let ledger = ledger_probe(execution);
        execution.run_unit(|| {
            source.0.push(Payload {
                tag: 31,
                bytes: Vec::new(),
                ledger,
                drops: StdArc::clone(&drops),
            })
        })?;
        let source_bytes = source.0.capacity() as u64 * size_of::<Payload>() as u64 - 1;
        execution.actions.resize(&mut source.1, source_bytes)?;
        let source = source.1.bind_storage(source.0);
        let header = SharedOutputStorage::<Vec<Payload>>::header_bytes().unwrap();
        charged = source_bytes + header;
        execution.with_output_storage::<_, RuntimeError>(|storage| {
            storage
                .build_shared::<Vec<Payload>, Infallible, 0>([], 0, |storage| {
                    let ledger = ledger_probe(storage.execution());
                    assert_eq!(ledger.current_live_bytes(), charged);
                    let cause = storage.adopt_scratch_vec(source).err().unwrap();
                    assert_eq!(cause, RuntimeError::ConstructionInvariantUnverified);
                    assert_eq!(ledger.current_live_bytes(), header);
                    assert_eq!(storage.bytes(), header);
                    assert_eq!(storage.adopt_scratch_vec(spare).err(), Some(cause.clone()));
                    assert_eq!(ledger.active_reservations(), 1);
                    Err(cause.into())
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        })
    });
    assert_eq!(
        result.err(),
        Some(RuntimeError::ConstructionInvariantUnverified)
    );
    assert_eq!(*drops.lock().unwrap(), [(31, charged)]);
    let ledger = operation.test_shared_probe();
    assert_eq!(ledger.current_live_bytes(), 0);
    assert_eq!(ledger.active_reservations(), 0);
    let finished = operation
        .finish_without_output(None, test_final_progress())
        .unwrap();
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph)
    );
    assert_eq!(finished.resources.peak_live_bytes(), charged);
}

#[test]
fn failed_unique_header_drops_the_complete_field_before_the_root_refund() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 1);
    let drops = DropLog::default();
    crate::retained::fail_next_final_owner_allocation();
    let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
        execution.with_output_storage::<_, RuntimeError>(|storage| {
            let field = storage
                .build_unique::<_, Infallible, 0>([], 0, |storage| {
                    let execution = storage.execution();
                    let ledger = ledger_probe(execution);
                    let value = execution.run_unit(|| Payload {
                        tag: 13,
                        bytes: Vec::new(),
                        ledger,
                        drops: StdArc::clone(&drops),
                    })?;
                    Ok((value, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime);
            assert!(matches!(field, Err(RuntimeError::AllocationFailed)));
            Ok(())
        })
    });
    assert!(matches!(result, Err(RuntimeError::AllocationFailed)));
    let ledger = operation.test_shared_probe();
    assert_eq!(
        drops.lock().unwrap().as_slice(),
        &[(13, SharedOutputStorage::<Payload>::header_bytes().unwrap())]
    );
    assert_eq!(ledger.current_live_bytes(), 0);
    assert_eq!(ledger.active_reservations(), 0);
    let finished = operation
        .finish_without_output(Some(13), test_final_progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
    ));
    assert_eq!(finished.resources.attempted_work(), 1);
    assert_eq!(finished.resources.consumed_work(), 1);
}

#[test]
fn accepted_unique_field_preserves_backing_and_exclusive_mutation() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 1);
    let (root, origin) = operation
        .with_output_execution::<_, RuntimeError>(|execution| {
            let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_unique::<_, Infallible, 0>([], 0, |storage| {
                        let execution = storage.execution();
                        Ok((execution.run_unit(|| [3_u64, 5, 7])?, 0))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })?;
            Ok((root, execution.origin()))
        })
        .unwrap();
    let address = root.as_ref().as_ref() as *const [u64; 3];
    let finished = operation
        .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(11))
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(
        finished.resources.peak_live_bytes(),
        SharedOutputStorage::<[u64; 3]>::header_bytes().unwrap()
    );
    let (root, generation) = finished.output.unwrap();
    assert_eq!(generation, 11);
    let mut field = root.into_inner();
    assert_eq!(field.as_ref() as *const [u64; 3], address);
    field.as_mut()[1] = 17;
    assert_eq!(*field.as_ref(), [3, 17, 7]);
}

#[test]
fn nested_fields_keep_the_parent_envelope_and_shrink_only_their_own_contribution() {
    let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
    let independent_plan = CapacityPlan::for_type::<u8>(0, 0, 2).unwrap();
    let parent_plan = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
    let child_plan = CapacityPlan::for_type::<u8>(0, 0, 5).unwrap();
    let parent_envelope = parent_plan.envelope_delta_bytes();
    let child_envelope = child_plan.envelope_delta_bytes();
    let ((root, independent), origin) = operation
        .with_output_execution::<_, RuntimeError>(|execution| {
            let mut reservation = execution
                .actions
                .reserve_retained(keys.dimension, independent_plan.envelope_delta_bytes())?;
            let mut bytes = Vec::<u8>::new();
            bytes
                .try_reserve_exact(independent_plan.allocator_additional())
                .map_err(|_| RuntimeError::AllocationFailed)?;
            let actual = independent_plan.finish(0, bytes.capacity()).unwrap();
            execution.actions.resize(&mut reservation, actual)?;
            execution.run_unit(|| bytes.push(7))?;
            let independent = reservation.bind_storage(bytes);
            let independent_bytes = independent.as_ref().capacity() as u64;
            let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_inline::<_, Infallible, 1>([parent_plan], 0, |storage| {
                        let ledger = ledger_probe(storage.execution());
                        assert_eq!(
                            ledger.current_live_bytes(),
                            independent_bytes + parent_envelope
                        );
                        let child = storage
                            .build_inline::<_, Infallible, 1>([child_plan], 0, |storage| {
                                let execution = storage.execution();
                                assert_eq!(
                                    ledger.current_live_bytes(),
                                    independent_bytes + parent_envelope + child_envelope
                                );
                                let mut bytes = Vec::<u8>::new();
                                bytes
                                    .try_reserve_exact(child_plan.allocator_additional())
                                    .map_err(|_| RuntimeError::AllocationFailed)?;
                                let actual = child_plan.finish(0, bytes.capacity()).unwrap();
                                execution.run_unit(|| bytes.push(23))?;
                                Ok((bytes, actual))
                            })
                            .map_err(StoreOutputStorageBuildError::into_runtime)?;
                        assert!((child.capacity() as u64) < child_envelope);
                        assert_eq!(
                            ledger.current_live_bytes(),
                            independent_bytes + parent_envelope + child.capacity() as u64
                        );
                        let execution = storage.execution();
                        assert_eq!(execution.consumed_work()?, 2);
                        let mut parent = Vec::<u8>::new();
                        parent
                            .try_reserve_exact(parent_plan.allocator_additional())
                            .map_err(|_| RuntimeError::AllocationFailed)?;
                        let actual = parent_plan.finish(0, parent.capacity()).unwrap();
                        execution.run_unit(|| parent.push(11))?;
                        execution.run_unit(|| parent.push(17))?;
                        Ok(((parent, child), actual))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })?;
            Ok(((root, independent), execution.origin()))
        })
        .unwrap();
    let (parent, child) = root.as_ref();
    assert_eq!(parent.as_slice(), &[11, 17]);
    assert_eq!(child.as_slice(), &[23]);
    assert!((parent.capacity() as u64) < parent_envelope);
    let independent_bytes = independent.as_ref().capacity() as u64;
    let actual = (parent.capacity() + child.capacity()) as u64;
    let ledger = operation.test_shared_probe();
    assert_eq!(ledger.current_live_bytes(), independent_bytes + actual);
    assert_eq!(
        operation
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        actual
    );
    assert_eq!(
        operation
            .dimension(keys.dimension)
            .unwrap()
            .current_live_bytes(),
        independent_bytes
    );
    let finished = operation
        .finish_output(
            Some((origin, (root, independent))),
            None,
            test_final_progress(),
            || Ok(7),
        )
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert!(!ledger.is_available());
    assert_eq!(
        finished.resources.peak_live_bytes(),
        independent_bytes + parent_envelope + child_envelope
    );
    assert_eq!(
        (
            finished.resources.attempted_work(),
            finished.resources.consumed_work()
        ),
        (4, 4)
    );
    let ((root, independent), generation) = finished.output.unwrap();
    assert_eq!(generation, 7);
    let (parent, child) = root.into_inner();
    assert_eq!(parent, [11, 17]);
    assert_eq!(child, [23]);
    assert_eq!(independent.as_ref(), &[7]);
}

#[test]
fn incremental_dimension_and_aggregate_limits_accept_exact_and_deny_one_short_before_effects() {
    let keys = test_keys();
    let first_plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let second_plan = CapacityPlan::for_type::<u8>(0, 0, 8).unwrap();
    let first_envelope = first_plan.envelope_delta_bytes();
    let retained_envelope = first_envelope + second_plan.envelope_delta_bytes();
    for aggregate in [false, true] {
        for one_short in [false, true] {
            let limit = retained_envelope + (if aggregate { 8 } else { 0 }) - u64::from(one_short);
            let limits = LedgerLimits::new(
                if aggregate { limit } else { u64::MAX },
                &[
                    (
                        TestDimension::ScratchBytes,
                        DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
                    ),
                    (
                        TestDimension::RetainedBytes,
                        DimensionPolicy::reservable_bytes(
                            u64::MAX,
                            u64::MAX,
                            if aggregate { u64::MAX } else { limit },
                        ),
                    ),
                    (TestDimension::Work, DimensionPolicy::counter(8, 8)),
                ],
            )
            .unwrap();
            let mut operation =
                TestOperation::try_new(OperationControl::default(), limits, execution_policy(keys))
                    .unwrap();
            let scratch_bytes = 8;
            let scratch = operation
                .with_exclusive_execution::<_, RuntimeError>(|execution| {
                    Ok(execution
                        .ordinary_storage()
                        .reserve(keys.dimension, scratch_bytes)?
                        .bind_storage([0_u8; 8]))
                })
                .unwrap();
            let ledger = operation.test_shared_probe();
            let mut built = false;
            let mut returned = false;
            let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
                let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                    let first = storage
                        .build_inline::<_, Infallible, 1>([first_plan], 0, |storage| {
                            let execution = storage.execution();
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(first_plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = first_plan.finish(0, bytes.capacity()).unwrap();
                            execution.run_unit(|| bytes.push(11))?;
                            Ok((bytes, actual))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime)?;
                    let second = storage
                        .build_inline::<_, Infallible, 1>([second_plan], 0, |storage| {
                            assert_eq!(
                                ledger.current_live_bytes(),
                                scratch_bytes + retained_envelope
                            );
                            let execution = storage.execution();
                            built = true;
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(second_plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = second_plan.finish(0, bytes.capacity()).unwrap();
                            execution.run_unit(|| bytes.push(17))?;
                            Ok((bytes, actual))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime);
                    if one_short {
                        assert!(matches!(second, Err(RuntimeError::Ledger(_))));
                        return Ok((first, Vec::new()));
                    }
                    let second = second?;
                    returned = true;
                    Ok((first, second))
                })?;
                Ok((root, execution.origin()))
            });
            assert_eq!((built, returned), (!one_short, !one_short));
            if one_short {
                assert_eq!(
                    result.err().expect("the second field must be denied"),
                    RuntimeError::Ledger(LedgerCause::LimitExceeded {
                        dimension: TestDimension::RetainedBytes,
                        class: CounterClass::Live,
                        value: retained_envelope + if aggregate { scratch_bytes } else { 0 },
                        limit,
                    })
                );
                assert_eq!(ledger.current_live_bytes(), scratch_bytes);
                assert_eq!(
                    operation
                        .dimension(keys.retained_dimension)
                        .unwrap()
                        .current_live_bytes(),
                    0
                );
                drop(scratch);
                let finished = operation
                    .finish_without_output(None, test_final_progress())
                    .unwrap();
                assert!(
                    matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                    if cause.class() == StorePreparationFailureClass::Ledger)
                );
                assert_eq!(
                    (
                        finished.resources.attempted_work(),
                        finished.resources.consumed_work()
                    ),
                    (1, 1)
                );
                assert_eq!(
                    finished.resources.peak_live_bytes(),
                    scratch_bytes + first_envelope
                );
            } else {
                let (root, origin) = result.unwrap();
                assert_eq!(root.as_ref().0, [11]);
                assert_eq!(root.as_ref().1, [17]);
                assert_eq!(
                    ledger.current_live_bytes(),
                    scratch_bytes + retained_envelope
                );
                drop(scratch);
                let finished = operation
                    .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(7))
                    .unwrap();
                assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
                assert_eq!(
                    (
                        finished.resources.attempted_work(),
                        finished.resources.consumed_work()
                    ),
                    (2, 2)
                );
                assert_eq!(
                    finished.resources.peak_live_bytes(),
                    scratch_bytes + retained_envelope
                );
                let (root, _) = finished.output.unwrap();
                let (first, second) = root.into_inner();
                assert_eq!(first, [11]);
                assert_eq!(second, [17]);
            }
            assert!(!ledger.is_available());
        }
    }
}

#[test]
fn dropping_one_pending_root_preserves_the_other_roots_payload_and_charge() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 8);
    let drops = DropLog::default();
    let first_plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let second_plan = CapacityPlan::for_type::<u8>(0, 0, 8).unwrap();
    let (first, second, origin) = operation
        .with_output_execution::<_, RuntimeError>(|execution| {
            let first = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_inline::<_, Infallible, 1>([first_plan], 0, |storage| {
                        let execution = storage.execution();
                        let ledger = ledger_probe(execution);
                        let mut bytes = Vec::<u8>::new();
                        bytes
                            .try_reserve_exact(first_plan.allocator_additional())
                            .map_err(|_| RuntimeError::AllocationFailed)?;
                        let actual = first_plan.finish(0, bytes.capacity()).unwrap();
                        execution.run_unit(|| bytes.push(11))?;
                        Ok((
                            Payload {
                                tag: 1,
                                bytes,
                                ledger,
                                drops: StdArc::clone(&drops),
                            },
                            actual,
                        ))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })?;
            let second = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_inline::<_, Infallible, 1>([second_plan], 0, |storage| {
                        let execution = storage.execution();
                        let ledger = ledger_probe(execution);
                        let mut bytes = Vec::<u8>::new();
                        bytes
                            .try_reserve_exact(second_plan.allocator_additional())
                            .map_err(|_| RuntimeError::AllocationFailed)?;
                        let actual = second_plan.finish(0, bytes.capacity()).unwrap();
                        execution.run_unit(|| bytes.push(17))?;
                        Ok((
                            Payload {
                                tag: 2,
                                bytes,
                                ledger,
                                drops: StdArc::clone(&drops),
                            },
                            actual,
                        ))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })?;
            Ok((first, second, execution.origin()))
        })
        .unwrap();
    let ledger = operation.test_shared_probe();
    let first_bytes = first.as_ref().bytes.capacity() as u64;
    let second_bytes = second.as_ref().bytes.capacity() as u64;
    assert_eq!(ledger.current_live_bytes(), first_bytes + second_bytes);
    drop(first);
    assert_eq!(*drops.lock().unwrap(), [(1, first_bytes + second_bytes)]);
    assert_eq!(ledger.current_live_bytes(), second_bytes);
    assert_eq!(second.as_ref().bytes, [17]);
    let finished = operation
        .finish_output(Some((origin, second)), None, test_final_progress(), || {
            Ok(7)
        })
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert!(!ledger.is_available());
    assert_eq!(
        (
            finished.resources.attempted_work(),
            finished.resources.consumed_work()
        ),
        (2, 2)
    );
    let (second, _) = finished.output.unwrap();
    let second = second.into_inner();
    assert_eq!(second.bytes, [17]);
    drop(second);
    assert_eq!(
        *drops.lock().unwrap(),
        [(1, first_bytes + second_bytes), (2, 0)]
    );
}

#[test]
fn nested_failures_drop_every_partial_payload_before_root_refund_and_keep_real_work() {
    #[derive(Clone, Copy, Debug)]
    enum Failure {
        Semantic,
        ActionUnwind,
        WorkAdmission(u64),
    }

    let first_plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let child_plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let parent_plan = CapacityPlan::for_type::<u8>(0, 0, 8).unwrap();
    let charged = first_plan.envelope_delta_bytes()
        + parent_plan.envelope_delta_bytes()
        + SharedOutputStorage::<Payload>::header_bytes().unwrap()
        + child_plan.envelope_delta_bytes();
    for failure in [
        Failure::Semantic,
        Failure::ActionUnwind,
        Failure::WorkAdmission(2),
        Failure::WorkAdmission(3),
    ] {
        let work_limit = match failure {
            Failure::WorkAdmission(limit) => limit,
            _ => 8,
        };
        let (mut operation, _) = direct_operation(OperationControl::default(), work_limit);
        let drops = DropLog::default();
        let mut built = false;
        let mut written = 0;
        let mut returned = false;
        let result = operation.with_output_execution::<_, BuildError>(|execution| {
            execution.with_output_storage::<_, BuildError>(|storage| {
                let first = storage.build_inline::<_, u8, 1>([first_plan], 0, |storage| {
                    let execution = storage.execution();
                    let ledger = ledger_probe(execution);
                    let mut bytes = Vec::<u8>::new();
                    bytes
                        .try_reserve_exact(first_plan.allocator_additional())
                        .map_err(|_| RuntimeError::AllocationFailed)?;
                    let actual = first_plan.finish(0, bytes.capacity()).unwrap();
                    execution.run_unit(|| bytes.push(11))?;
                    Ok((
                        Payload {
                            tag: 1,
                            bytes,
                            ledger,
                            drops: StdArc::clone(&drops),
                        },
                        actual,
                    ))
                })?;
                storage.build_inline::<(), u8, 1>([parent_plan], 0, |storage| {
                    let child = storage
                        .build_shared::<_, Infallible, 1>([child_plan], 0, |storage| {
                            let execution = storage.execution();
                            let ledger = ledger_probe(execution);
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(child_plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = child_plan.finish(0, bytes.capacity()).unwrap();
                            execution.run_unit(|| bytes.push(23))?;
                            Ok((
                                Payload {
                                    tag: 2,
                                    bytes,
                                    ledger,
                                    drops: StdArc::clone(&drops),
                                },
                                actual,
                            ))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime)?;
                    assert_eq!(child.as_ref().bytes, [23]);
                    let execution = storage.execution();
                    let ledger = ledger_probe(execution);
                    built = true;
                    let mut bytes = Vec::<u8>::new();
                    bytes
                        .try_reserve_exact(parent_plan.allocator_additional())
                        .map_err(|_| RuntimeError::AllocationFailed)?;
                    let mut partial = Payload {
                        tag: 3,
                        bytes,
                        ledger,
                        drops: StdArc::clone(&drops),
                    };
                    for byte in [31, 37] {
                        execution.run_unit(|| {
                            partial.bytes.push(byte);
                            written += 1;
                        })?;
                    }
                    match failure {
                        Failure::Semantic => Err(BuildError::Rejected(41)),
                        Failure::ActionUnwind => {
                            execution.run_unit::<()>(|| panic!("pending output action panic"))?;
                            unreachable!()
                        }
                        Failure::WorkAdmission(_) => {
                            panic!("denied work completed every writer action")
                        }
                    }
                })?;
                returned = true;
                Ok(first)
            })
        });
        let error = result.err().expect("the complete root must abort");
        let (expected_error, expected_work, class, requested) = match failure {
            Failure::Semantic => (
                BuildError::Rejected(41),
                (4, 4),
                StorePreparationFailureClass::Requested,
                Some(41),
            ),
            Failure::ActionUnwind => (
                RuntimeError::BuilderPanicked.into(),
                (5, 4),
                StorePreparationFailureClass::ProductGraph,
                None,
            ),
            Failure::WorkAdmission(limit) => (
                RuntimeError::Ledger(LedgerCause::LimitExceeded {
                    dimension: TestDimension::Work,
                    class: CounterClass::Attempted,
                    value: limit + 1,
                    limit,
                })
                .into(),
                (limit + 1, limit),
                StorePreparationFailureClass::Ledger,
                None,
            ),
        };
        assert_eq!(error, expected_error, "{failure:?}");
        assert!(built);
        assert_eq!(
            written,
            match failure {
                Failure::WorkAdmission(limit) => limit - 2,
                _ => 2,
            },
            "{failure:?}"
        );
        assert!(!returned);
        let mut observed = drops.lock().unwrap().clone();
        observed.sort_unstable_by_key(|(tag, _)| *tag);
        assert_eq!(
            observed,
            (1..=3).map(|tag| (tag, charged)).collect::<Vec<_>>(),
            "{failure:?}"
        );
        let ledger = operation.test_shared_probe();
        assert_eq!(ledger.current_live_bytes(), 0);
        let finished = operation
            .finish_without_output(requested, test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
        assert!(
            matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
            if cause.class() == class)
        );
        assert_eq!(finished.control_cause, None);
        assert_eq!(finished.resources.peak_live_bytes(), charged);
        assert_eq!(
            (
                finished.resources.attempted_work(),
                finished.resources.consumed_work()
            ),
            expected_work,
            "{failure:?}"
        );
        assert!(!ledger.is_available());
    }
}

#[test]
fn source_read_keeps_its_typed_error_when_only_the_read_is_affordable() {
    let plan = CapacityPlan::for_type::<u8>(0, 0, 1).unwrap();
    for read_rejects in [false, true] {
        let (mut operation, _) = direct_operation(OperationControl::default(), 1);
        let mut reads = 0;
        let mut writes = 0;
        let result = operation.with_output_execution::<_, BuildError>(|execution| {
            execution.with_output_storage::<_, BuildError>(|storage| {
                storage.build_inline::<_, u8, 1>([plan], 0, |storage| {
                    let execution = storage.execution();
                    let mut bytes = Vec::<u8>::new();
                    bytes
                        .try_reserve_exact(plan.allocator_additional())
                        .map_err(|_| RuntimeError::AllocationFailed)?;
                    let actual = plan.finish(0, bytes.capacity()).unwrap();
                    let byte = execution
                        .run_bounded(17, || {
                            reads += 1;
                            if read_rejects { Err(41) } else { Ok(23) }
                        })?
                        .map_err(BuildError::Rejected)?;
                    execution.run_unit(|| {
                        writes += 1;
                        bytes.push(byte);
                    })?;
                    Ok((bytes, actual))
                })
            })
        });
        let expected_error = if read_rejects {
            BuildError::Rejected(41)
        } else {
            RuntimeError::Ledger(LedgerCause::LimitExceeded {
                dimension: TestDimension::Work,
                class: CounterClass::Attempted,
                value: 2,
                limit: 1,
            })
            .into()
        };
        assert_eq!(result.err(), Some(expected_error));
        assert_eq!((reads, writes), (1, 0));
        let ledger = operation.test_shared_probe();
        assert_eq!(ledger.current_live_bytes(), 0);
        let finished = operation
            .finish_without_output(read_rejects.then_some(41), test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
        assert_eq!(finished.control_cause, None);
        let expected_class = if read_rejects {
            StorePreparationFailureClass::Requested
        } else {
            StorePreparationFailureClass::Ledger
        };
        assert!(
            matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
            if cause.class() == expected_class && (!read_rejects || cause.code() == 41))
        );
        assert_eq!(
            (
                finished.resources.attempted_work(),
                finished.resources.consumed_work()
            ),
            (if read_rejects { 1 } else { 2 }, 1)
        );
        assert!(!ledger.is_available());
    }
}

#[test]
fn caught_writer_failures_cannot_resume_or_publish_an_earlier_root() {
    let plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    for action_unwinds in [false, true] {
        let limit = if action_unwinds { 3 } else { 2 };
        let (mut operation, _) = direct_operation(OperationControl::default(), limit);
        let drops = DropLog::default();
        let expected_error = if action_unwinds {
            RuntimeError::ObservedWorkOutstanding
        } else {
            RuntimeError::Ledger(LedgerCause::LimitExceeded {
                dimension: TestDimension::Work,
                class: CounterClass::Attempted,
                value: 3,
                limit: 2,
            })
        };
        let mut resumed = false;
        let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
            let mut earlier = None;
            for tag in [1, 2] {
                let built = execution.with_output_storage::<_, RuntimeError>(|storage| {
                    storage
                        .build_inline::<_, Infallible, 1>([plan], 0, |storage| {
                            let execution = storage.execution();
                            let ledger = ledger_probe(execution);
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = plan.finish(0, bytes.capacity()).unwrap();
                            let mut payload = Payload {
                                tag,
                                bytes,
                                ledger,
                                drops: StdArc::clone(&drops),
                            };
                            execution.run_unit(|| payload.bytes.push(tag))?;
                            if tag == 2 {
                                if action_unwinds {
                                    let unwind = catch_unwind(AssertUnwindSafe(|| {
                                        execution.run_unit::<()>(|| {
                                            panic!("caught final writer action panic")
                                        })
                                    }));
                                    assert!(unwind.is_err());
                                } else {
                                    let denied =
                                        execution.run_unit(|| payload.bytes.push(99)).unwrap_err();
                                    assert_eq!(RuntimeError::from(denied), expected_error);
                                }
                            }
                            Ok((payload, actual))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime)
                });
                if tag == 1 {
                    earlier = Some(built?);
                } else {
                    drop(built);
                }
            }
            let retry = execution.run_unit(|| resumed = true).unwrap_err();
            assert_eq!(RuntimeError::from(retry), expected_error);
            Ok((earlier.unwrap(), execution.origin()))
        });
        assert_eq!(result.err(), Some(expected_error));
        assert!(!resumed);
        assert_eq!(*drops.lock().unwrap(), [(2, 8), (1, 4)]);
        let ledger = operation.test_shared_probe();
        assert_eq!(ledger.current_live_bytes(), 0);
        assert_eq!(ledger.active_reservations(), 0);
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
        let expected_class = if action_unwinds {
            StorePreparationFailureClass::ProductGraph
        } else {
            StorePreparationFailureClass::Ledger
        };
        assert!(
            matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
            if cause.class() == expected_class
                && (!action_unwinds || cause.code() == crate::retained::UNFINISHED_ACTION_CODE))
        );
        assert_eq!(finished.control_cause, None);
        assert_eq!(
            (
                finished.resources.attempted_work(),
                finished.resources.consumed_work()
            ),
            (3, 2)
        );
        assert!(!ledger.is_available());
    }
}

#[test]
fn caught_copy_unwind_rejects_the_field_and_the_output_root() {
    for inside_field in [false, true] {
        let (mut operation, _) = direct_operation(OperationControl::default(), 1);
        let result = operation.with_output_execution::<(), RuntimeError>(|execution| {
            let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                let abort_copy = |execution: &mut Execution<'_>| {
                    let unwind = catch_unwind(AssertUnwindSafe(|| {
                        execution.run_copy::<()>(1, || panic!("caught copy panic"))
                    }));
                    assert!(unwind.is_err());
                };
                let field = storage.build_shared::<_, Infallible, 0>([], 0, |storage| {
                    if inside_field {
                        abort_copy(storage.execution());
                    }
                    Ok((37_u64, 0))
                });
                if inside_field {
                    assert_eq!(field.err(), Some(RuntimeError::ExecutionStopped.into()));
                    return Ok(None);
                }
                let field = field.map_err(StoreOutputStorageBuildError::into_runtime)?;
                abort_copy(storage.execution());
                Ok(Some(field))
            });
            assert_eq!(root.err(), Some(RuntimeError::ExecutionStopped));
            Ok(())
        });
        assert_eq!(result, Err(RuntimeError::ExecutionStopped));
        assert_eq!(operation.test_shared_probe().current_live_bytes(), 0);
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
        assert_eq!(finished.resources.attempted_work(), 1);
        assert_eq!(finished.resources.consumed_work(), 0);
        assert!(
            matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
                && cause.code() == crate::retained::StoreExecutionState::ABANDONED)
        );
    }
}

#[test]
fn late_cancellation_and_generation_rejection_drop_the_root_without_publication() {
    for cancel in [false, true] {
        let token = CancellationToken::new();
        let (mut operation, keys) = direct_operation(
            OperationControl::default().with_cancellation(token.clone()),
            8,
        );
        let drops = DropLog::default();
        let (root, origin) = operation
            .with_output_execution::<_, RuntimeError>(|execution| {
                let mut source = scratch_vec::<u8>(execution, 4)?;
                execution.run_unit(|| source.0.push(11))?;
                execution.run_unit(|| source.0.push(17))?;
                let source = source.1.bind_storage(source.0);
                let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                    storage
                        .build_shared::<_, Infallible, 0>([], 0, |storage| {
                            let ledger = ledger_probe(storage.execution());
                            let bytes = storage.adopt_scratch_vec(source)?;
                            Ok((
                                Payload {
                                    tag: 1,
                                    bytes,
                                    ledger,
                                    drops: StdArc::clone(&drops),
                                },
                                0,
                            ))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime)
                })?;
                Ok((root, execution.origin()))
            })
            .unwrap();
        assert_eq!(root.as_ref().as_ref().bytes, [11, 17]);
        let ledger = operation.test_shared_probe();
        let charged = SharedOutputStorage::<Payload>::header_bytes().unwrap()
            + root.as_ref().as_ref().bytes.capacity() as u64;
        assert_eq!(ledger.current_live_bytes(), charged);
        assert_eq!(
            operation
                .dimension(keys.retained_dimension)
                .unwrap()
                .current_live_bytes(),
            charged
        );
        if cancel {
            token.cancel();
        }
        let mut generations = 0;
        let finished = operation
            .finish_output(Some((origin, root)), None, test_final_progress(), || {
                generations += 1;
                Err::<u64, _>(97)
            })
            .unwrap();
        assert!(finished.output.is_none());
        assert_eq!(generations, usize::from(!cancel));
        if cancel {
            assert!(matches!(
                finished.control_cause,
                Some(ControlCause::Cancelled { .. })
            ));
            assert!(
                matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Control)
            );
        } else {
            assert_eq!(finished.control_cause, None);
            assert!(
                matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Requested && cause.code() == 97)
            );
        }
        assert_eq!(*drops.lock().unwrap(), [(1, charged)]);
        assert_eq!(
            (
                finished.resources.attempted_work(),
                finished.resources.consumed_work()
            ),
            (2, 2)
        );
        assert!(!ledger.is_available());
    }
}

#[test]
fn plain_shared_alias_survives_success_and_root_drop_and_is_not_recharged_by_an_edit() {
    let (mut operation, _) = direct_operation(OperationControl::default(), 8);
    let drops = DropLog::default();
    let plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let (root, origin) = operation
        .with_output_execution::<_, RuntimeError>(|execution| {
            let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_shared::<_, Infallible, 1>([plan], 0, |storage| {
                        let execution = storage.execution();
                        let ledger = ledger_probe(execution);
                        let mut bytes = Vec::<u8>::new();
                        bytes
                            .try_reserve_exact(plan.allocator_additional())
                            .map_err(|_| RuntimeError::AllocationFailed)?;
                        let actual = plan.finish(0, bytes.capacity()).unwrap();
                        execution.run_unit(|| bytes.push(23))?;
                        Ok((
                            Payload {
                                tag: 1,
                                bytes,
                                ledger,
                                drops: StdArc::clone(&drops),
                            },
                            actual,
                        ))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })?;
            Ok((root, execution.origin()))
        })
        .unwrap();
    let ledger = operation.test_shared_probe();
    let finished = operation
        .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(7))
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert!(!ledger.is_available());
    let (root, _) = finished.output.unwrap();
    let alias = root.as_ref().share();
    assert!(std::ptr::eq(root.as_ref().as_ref(), alias.as_ref()));
    drop(root);
    assert_eq!(alias.as_ref().bytes, [23]);
    assert!(drops.lock().unwrap().is_empty());

    let keys = test_keys();
    let limits = LedgerLimits::new(
        0,
        &[
            (
                TestDimension::ScratchBytes,
                DimensionPolicy::reservable_bytes(0, 0, 0),
            ),
            (
                TestDimension::RetainedBytes,
                DimensionPolicy::reservable_bytes(0, 0, 0),
            ),
            (TestDimension::Work, DimensionPolicy::counter(0, 0)),
        ],
    )
    .unwrap();
    let mut edit =
        TestOperation::try_new(OperationControl::default(), limits, execution_policy(keys))
            .unwrap();
    let (shared, origin) = edit
        .with_output_execution::<_, RuntimeError>(|execution| {
            Ok((alias.share(), execution.origin()))
        })
        .unwrap();
    assert!(std::ptr::eq(shared.as_ref(), alias.as_ref()));
    assert_eq!(
        edit.dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        0
    );
    let finished = edit
        .finish_output(Some((origin, shared)), None, test_final_progress(), || {
            Ok(8)
        })
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    assert_eq!(finished.resources.peak_live_bytes(), 0);
    assert_eq!(
        (
            finished.resources.attempted_work(),
            finished.resources.consumed_work()
        ),
        (0, 0)
    );
    let (edited, _) = finished.output.unwrap();
    drop(alias);
    assert_eq!(edited.as_ref().bytes, [23]);
    assert!(drops.lock().unwrap().is_empty());
    drop(edited);
    assert_eq!(*drops.lock().unwrap(), [(1, 0)]);
}
