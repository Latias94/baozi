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
use std::sync::{Arc as StdArc, Mutex};

type Execution<'op> = StoreOutputExecution<'op, TestOwner, TestProgress, TestUnit, TestDimension>;
type RuntimeError = StoreRuntimeError<TestDimension>;
type BuildError = StoreOutputStorageBuildError<u8, TestDimension>;
type DropLog = StdArc<Mutex<Vec<(u8, u64)>>>;

fn ledger_probe(execution: &Execution<'_>) -> LedgerTestProbe<TestDimension> {
    execution
        .actions
        .context
        .parts
        .ordinary
        .storage
        .test_shared_probe()
        .expect("real storage admission has issued a shared ledger")
}

struct Payload {
    tag: u8,
    bytes: Vec<u8>,
    ledger: LedgerTestProbe<TestDimension>,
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
        execution.with_output_storage::<_, RuntimeError>(|storage| {
            storage
                .build_shared::<_, Infallible, 0>([], 1, 0, |control| {
                    let ledger = control
                        .ordinary
                        .storage
                        .test_shared_probe()
                        .expect("shared header admission creates the original storage owner");
                    let value = control.run_unit(|| Payload {
                        tag: 9,
                        bytes: Vec::new(),
                        ledger,
                        drops: StdArc::clone(&drops),
                    })?;
                    Ok((value, 0))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        })
    });
    assert!(matches!(result, Err(RuntimeError::AllocationFailed)));
    let ledger = operation.test_shared_probe();
    let observed = drops.lock().unwrap();
    assert_eq!(
        observed.as_slice(),
        &[(9, SharedOutputStorage::<Payload>::header_bytes().unwrap())]
    );
    assert_eq!(ledger.current_live_bytes(), 0);
    assert_eq!(ledger.active_reservations(), 0);
    drop(observed);
    let finished = operation
        .finish_without_output(Some(9), test_final_progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(finished.resources.attempted_work(), 1);
    assert_eq!(finished.resources.consumed_work(), 1);
}

#[test]
fn nested_fields_keep_the_parent_envelope_and_shrink_only_their_own_contribution() {
    let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
    let independent_plan = CapacityPlan::for_type::<u8>(0, 0, 2).unwrap();
    let parent_plan = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
    let child_plan = CapacityPlan::for_type::<u8>(0, 0, 5).unwrap();
    let parent_envelope = parent_plan.envelope_delta_bytes().unwrap();
    let child_envelope = child_plan.envelope_delta_bytes().unwrap();
    let ((root, independent), origin) = operation
        .with_output_execution::<_, RuntimeError>(|execution| {
            let mut reservation = execution.actions.reserve_retained(
                keys.dimension,
                independent_plan.envelope_delta_bytes().unwrap(),
            )?;
            let mut bytes = Vec::<u8>::new();
            bytes
                .try_reserve_exact(independent_plan.allocator_additional())
                .map_err(|_| RuntimeError::AllocationFailed)?;
            let actual = independent_plan.finish(0, bytes.capacity()).unwrap();
            execution.actions.resize(&mut reservation, actual)?;
            execution.run_unit(|| bytes.push(7))?;
            let independent = reservation.bind_output_storage(bytes);
            let independent_bytes = independent.as_ref().capacity() as u64;
            let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_inline_prepared::<_, _, Infallible, 1>(
                        [parent_plan],
                        2,
                        0,
                        |storage| {
                            let ledger = ledger_probe(storage.execution());
                            assert_eq!(
                                ledger.current_live_bytes(),
                                independent_bytes + parent_envelope
                            );
                            let child = storage
                                .build_inline::<_, Infallible, 1>([child_plan], 1, 0, |control| {
                                    assert_eq!(
                                        ledger.current_live_bytes(),
                                        independent_bytes + parent_envelope + child_envelope
                                    );
                                    let mut bytes = Vec::<u8>::new();
                                    bytes
                                        .try_reserve_exact(child_plan.allocator_additional())
                                        .map_err(|_| RuntimeError::AllocationFailed)?;
                                    let actual = child_plan.finish(0, bytes.capacity()).unwrap();
                                    control.run_unit(|| bytes.push(23))?;
                                    Ok((bytes, actual))
                                })
                                .map_err(StoreOutputStorageBuildError::into_runtime)?;
                            assert!((child.capacity() as u64) < child_envelope);
                            assert_eq!(
                                ledger.current_live_bytes(),
                                independent_bytes + parent_envelope + child.capacity() as u64
                            );
                            Ok(child)
                        },
                        |child, control| {
                            let mut parent = Vec::<u8>::new();
                            parent
                                .try_reserve_exact(parent_plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = parent_plan.finish(0, parent.capacity()).unwrap();
                            control.run_unit(|| parent.push(11))?;
                            control.run_unit(|| parent.push(17))?;
                            Ok(((parent, child), actual))
                        },
                    )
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
    assert_eq!(independent.into_inner(), [7]);
}

#[test]
fn incremental_dimension_and_aggregate_limits_accept_exact_and_deny_one_short_before_effects() {
    let keys = test_keys();
    let first_plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let second_plan = CapacityPlan::for_type::<u8>(0, 0, 8).unwrap();
    let first_envelope = first_plan.envelope_delta_bytes().unwrap();
    let retained_envelope = first_envelope + second_plan.envelope_delta_bytes().unwrap();
    for aggregate in [false, true] {
        for one_short in [false, true] {
            let limit = retained_envelope + (if aggregate { 8 } else { 0 }) - u64::from(one_short);
            let limits = LedgerLimits::new(
                if aggregate { limit } else { u64::MAX },
                [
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
                ]
                .into_iter(),
            )
            .unwrap();
            let mut operation =
                TestOperation::try_new(OperationControl::default(), limits, execution_policy(keys))
                    .unwrap();
            let scratch = operation
                .with_exclusive_execution::<_, RuntimeError>(|execution| {
                    execution.allocate_bytes(keys.dimension, 8)
                })
                .unwrap();
            let scratch_bytes = scratch.as_ref().capacity() as u64;
            let ledger = operation.test_shared_probe();
            let mut prepared = false;
            let mut built = false;
            let mut returned = false;
            let result = operation.with_output_execution::<_, RuntimeError>(|execution| {
                let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                    let first = storage
                        .build_inline::<_, Infallible, 1>([first_plan], 1, 0, |control| {
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(first_plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = first_plan.finish(0, bytes.capacity()).unwrap();
                            control.run_unit(|| bytes.push(11))?;
                            Ok((bytes, actual))
                        })
                        .map_err(StoreOutputStorageBuildError::into_runtime)?;
                    let second = storage
                        .build_inline_prepared::<_, _, Infallible, 1>(
                            [second_plan],
                            1,
                            0,
                            |_| {
                                prepared = true;
                                assert_eq!(
                                    ledger.current_live_bytes(),
                                    scratch_bytes + retained_envelope
                                );
                                Ok(())
                            },
                            |(), control| {
                                built = true;
                                let mut bytes = Vec::<u8>::new();
                                bytes
                                    .try_reserve_exact(second_plan.allocator_additional())
                                    .map_err(|_| RuntimeError::AllocationFailed)?;
                                let actual = second_plan.finish(0, bytes.capacity()).unwrap();
                                control.run_unit(|| bytes.push(17))?;
                                Ok((bytes, actual))
                            },
                        )
                        .map_err(StoreOutputStorageBuildError::into_runtime)?;
                    returned = true;
                    Ok((first, second))
                })?;
                Ok((root, execution.origin()))
            });
            assert_eq!(
                (prepared, built, returned),
                (!one_short, !one_short, !one_short)
            );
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
                    .build_inline_prepared::<_, _, Infallible, 1>(
                        [first_plan],
                        1,
                        0,
                        |storage| Ok(ledger_probe(storage.execution())),
                        |ledger, control| {
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(first_plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = first_plan.finish(0, bytes.capacity()).unwrap();
                            control.run_unit(|| bytes.push(11))?;
                            Ok((
                                Payload {
                                    tag: 1,
                                    bytes,
                                    ledger,
                                    drops: StdArc::clone(&drops),
                                },
                                actual,
                            ))
                        },
                    )
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            })?;
            let second = execution.with_output_storage::<_, RuntimeError>(|storage| {
                storage
                    .build_inline_prepared::<_, _, Infallible, 1>(
                        [second_plan],
                        1,
                        0,
                        |storage| Ok(ledger_probe(storage.execution())),
                        |ledger, control| {
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(second_plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = second_plan.finish(0, bytes.capacity()).unwrap();
                            control.run_unit(|| bytes.push(17))?;
                            Ok((
                                Payload {
                                    tag: 2,
                                    bytes,
                                    ledger,
                                    drops: StdArc::clone(&drops),
                                },
                                actual,
                            ))
                        },
                    )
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
        IncompleteWork,
        ActionUnwind,
        WorkAdmission,
    }

    let first_plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let child_plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
    let parent_plan = CapacityPlan::for_type::<u8>(0, 0, 8).unwrap();
    let charged = first_plan.envelope_delta_bytes().unwrap()
        + parent_plan.envelope_delta_bytes().unwrap()
        + SharedOutputStorage::<Payload>::header_bytes().unwrap()
        + child_plan.envelope_delta_bytes().unwrap();
    for failure in [
        Failure::Semantic,
        Failure::IncompleteWork,
        Failure::ActionUnwind,
        Failure::WorkAdmission,
    ] {
        let work_limit = if matches!(failure, Failure::WorkAdmission) {
            2
        } else {
            8
        };
        let (mut operation, _) = direct_operation(OperationControl::default(), work_limit);
        let drops = DropLog::default();
        let mut built = false;
        let mut returned = false;
        let result = operation.with_output_execution::<_, BuildError>(|execution| {
            execution.with_output_storage::<_, BuildError>(|storage| {
                let first = storage.build_inline_prepared::<_, _, u8, 1>(
                    [first_plan],
                    1,
                    0,
                    |storage| Ok(ledger_probe(storage.execution())),
                    |ledger, control| {
                        let mut bytes = Vec::<u8>::new();
                        bytes
                            .try_reserve_exact(first_plan.allocator_additional())
                            .map_err(|_| RuntimeError::AllocationFailed)?;
                        let actual = first_plan.finish(0, bytes.capacity()).unwrap();
                        control.run_unit(|| bytes.push(11))?;
                        Ok((
                            Payload {
                                tag: 1,
                                bytes,
                                ledger,
                                drops: StdArc::clone(&drops),
                            },
                            actual,
                        ))
                    },
                )?;
                let parent = storage.build_inline_prepared::<_, _, u8, 1>(
                    [parent_plan],
                    5,
                    0,
                    |storage| {
                        let ledger = ledger_probe(storage.execution());
                        let child = storage
                            .build_shared::<_, Infallible, 1>([child_plan], 1, 0, |control| {
                                let mut bytes = Vec::<u8>::new();
                                bytes
                                    .try_reserve_exact(child_plan.allocator_additional())
                                    .map_err(|_| RuntimeError::AllocationFailed)?;
                                let actual = child_plan.finish(0, bytes.capacity()).unwrap();
                                control.run_unit(|| bytes.push(23))?;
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
                        Ok((child, ledger_probe(storage.execution())))
                    },
                    |(child, ledger), control| {
                        built = true;
                        let mut bytes = Vec::<u8>::new();
                        bytes
                            .try_reserve_exact(parent_plan.allocator_additional())
                            .map_err(|_| RuntimeError::AllocationFailed)?;
                        let actual = parent_plan.finish(0, bytes.capacity()).unwrap();
                        let mut partial = Payload {
                            tag: 3,
                            bytes,
                            ledger,
                            drops: StdArc::clone(&drops),
                        };
                        for byte in [31, 37] {
                            control.run_unit(|| partial.bytes.push(byte))?;
                        }
                        match failure {
                            Failure::Semantic => Err(BuildError::Rejected(41)),
                            Failure::IncompleteWork => Ok(((child, partial), actual)),
                            Failure::ActionUnwind => {
                                control.run_unit::<()>(|| panic!("pending output action panic"))?;
                                unreachable!()
                            }
                            Failure::WorkAdmission => panic!("denied work entered its writer"),
                        }
                    },
                )?;
                returned = true;
                Ok((first, parent))
            })
        });
        let error = result.err().expect("the complete root must abort");
        let (expected_error, expected_work, class, requested) = match failure {
            Failure::Semantic => (
                BuildError::Rejected(41),
                (7, 4),
                StorePreparationFailureClass::Requested,
                Some(41),
            ),
            Failure::IncompleteWork => (
                RuntimeError::ObservedWorkIncomplete.into(),
                (7, 4),
                StorePreparationFailureClass::ProductGraph,
                None,
            ),
            Failure::ActionUnwind => (
                RuntimeError::BuilderPanicked.into(),
                (7, 4),
                StorePreparationFailureClass::ProductGraph,
                None,
            ),
            Failure::WorkAdmission => (
                RuntimeError::Ledger(LedgerCause::LimitExceeded {
                    dimension: TestDimension::Work,
                    class: CounterClass::Attempted,
                    value: 7,
                    limit: 2,
                })
                .into(),
                (7, 2),
                StorePreparationFailureClass::Ledger,
                None,
            ),
        };
        assert_eq!(error, expected_error, "{failure:?}");
        assert_eq!(built, !matches!(failure, Failure::WorkAdmission));
        assert!(!returned);
        let mut observed = drops.lock().unwrap().clone();
        observed.sort_unstable_by_key(|(tag, _)| *tag);
        let expected_drops = if built { 3 } else { 2 };
        assert_eq!(
            observed,
            (1..=expected_drops)
                .map(|tag| (tag, charged))
                .collect::<Vec<_>>(),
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
fn late_cancellation_and_generation_rejection_drop_the_root_without_publication() {
    for cancel in [false, true] {
        let token = CancellationToken::new();
        let (mut operation, keys) = direct_operation(
            OperationControl::default().with_cancellation(token.clone()),
            8,
        );
        let drops = DropLog::default();
        let plan = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
        let (root, origin) = operation
            .with_output_execution::<_, RuntimeError>(|execution| {
                let root = execution.with_output_storage::<_, RuntimeError>(|storage| {
                    storage
                        .build_shared_prepared::<_, _, Infallible, 1>(
                            [plan],
                            2,
                            0,
                            |storage| Ok(ledger_probe(storage.execution())),
                            |ledger, control| {
                                let mut bytes = Vec::<u8>::new();
                                bytes
                                    .try_reserve_exact(plan.allocator_additional())
                                    .map_err(|_| RuntimeError::AllocationFailed)?;
                                let actual = plan.finish(0, bytes.capacity()).unwrap();
                                control.run_unit(|| bytes.push(11))?;
                                control.run_unit(|| bytes.push(17))?;
                                Ok((
                                    Payload {
                                        tag: 1,
                                        bytes,
                                        ledger,
                                        drops: StdArc::clone(&drops),
                                    },
                                    actual,
                                ))
                            },
                        )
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
                    .build_shared_prepared::<_, _, Infallible, 1>(
                        [plan],
                        1,
                        0,
                        |storage| Ok(ledger_probe(storage.execution())),
                        |ledger, control| {
                            let mut bytes = Vec::<u8>::new();
                            bytes
                                .try_reserve_exact(plan.allocator_additional())
                                .map_err(|_| RuntimeError::AllocationFailed)?;
                            let actual = plan.finish(0, bytes.capacity()).unwrap();
                            control.run_unit(|| bytes.push(23))?;
                            Ok((
                                Payload {
                                    tag: 1,
                                    bytes,
                                    ledger,
                                    drops: StdArc::clone(&drops),
                                },
                                actual,
                            ))
                        },
                    )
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
        [
            (
                TestDimension::ScratchBytes,
                DimensionPolicy::reservable_bytes(0, 0, 0),
            ),
            (
                TestDimension::RetainedBytes,
                DimensionPolicy::reservable_bytes(0, 0, 0),
            ),
            (TestDimension::Work, DimensionPolicy::counter(8, 8)),
        ]
        .into_iter(),
    )
    .unwrap();
    let mut edit =
        TestOperation::try_new(OperationControl::default(), limits, execution_policy(keys))
            .unwrap();
    let (root, origin) = edit
        .with_output_execution::<_, RuntimeError>(|execution| {
            let root = execution
                .with_output_storage::<_, RuntimeError>(|storage| storage.share_storage(&alias))?;
            Ok((root, execution.origin()))
        })
        .unwrap();
    assert!(std::ptr::eq(root.as_ref().as_ref(), alias.as_ref()));
    assert_eq!(
        edit.dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        0
    );
    let finished = edit
        .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(8))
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
    let (root, _) = finished.output.unwrap();
    let edited = root.into_inner();
    drop(alias);
    assert_eq!(edited.as_ref().bytes, [23]);
    assert!(drops.lock().unwrap().is_empty());
    drop(edited);
    assert_eq!(*drops.lock().unwrap(), [(1, 0)]);
}
