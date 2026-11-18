use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOwner, TestProgress, TestUnit, direct_operation, test_final_progress,
};
use crate::ledger::LedgerTestProbe;
use crate::{
    CancellationSignal, CancellationToken, CapacityPlan, OperationControl,
    StorePreparationFailureClass, StoreTerminalCause,
};
use std::convert::Infallible;
use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

type Storage<'borrow, 'op> =
    StoreOutputStorage<'borrow, 'op, TestOwner, TestProgress, TestUnit, TestDimension>;

#[test]
fn inline_storage_leaves_the_shared_allocation_failure_armed() {
    let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
    let before = operation
        .dimension(keys.retained_dimension)
        .unwrap()
        .current_live_bytes();
    let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
    crate::retained::fail_next_final_owner_allocation();
    let result =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution.with_output_storage::<_, StoreRuntimeError<TestDimension>>(|storage| {
                let bytes = storage
                    .build_inline::<_, Infallible, 1>([capacity], 0, |execution| {
                        let mut bytes = Vec::<u8>::new();
                        bytes
                            .try_reserve_exact(capacity.allocator_additional())
                            .map_err(|_| StoreRuntimeError::AllocationFailed)?;
                        let actual = capacity.finish(bytes.len(), bytes.capacity()).unwrap();
                        execution.run_unit(|| bytes.push(7))?;
                        Ok((bytes, actual))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)?;
                let probe = storage
                    .execution()
                    .actions
                    .context
                    .parts
                    .ordinary
                    .storage
                    .test_shared_probe()
                    .expect("the inline field has real backing admission");
                assert_eq!(bytes.as_slice(), &[7]);
                assert_eq!(probe.current_live_bytes(), before + bytes.capacity() as u64);
                storage
                    .build_shared::<(), Infallible, 0>([], 0, |_| Ok(((), 0)))
                    .map_err(StoreOutputStorageBuildError::into_runtime)?;
                Ok(bytes)
            })
        });
    assert!(matches!(result, Err(StoreRuntimeError::AllocationFailed)));
    let probe = operation.test_shared_probe();
    assert_eq!(probe.current_live_bytes(), before);
    let finished = operation
        .finish_without_output(Some(91), test_final_progress())
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(
        (
            finished.resources.attempted_work(),
            finished.resources.consumed_work()
        ),
        (1, 1)
    );
    assert!(!probe.is_available());
}

#[test]
fn inline_storage_destroys_payload_before_refund_and_outlives_the_completed_ledger() {
    struct Payload {
        values: Vec<u8>,
        ledger: LedgerTestProbe<TestDimension>,
        observed: Arc<AtomicU64>,
        drops: Arc<AtomicUsize>,
    }
    impl Drop for Payload {
        fn drop(&mut self) {
            self.observed
                .store(self.ledger.current_live_bytes(), Ordering::SeqCst);
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    for complete_first in [false, true] {
        let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
        let before = operation
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes();
        let observed = Arc::new(AtomicU64::new(u64::MAX));
        let drops = Arc::new(AtomicUsize::new(0));
        let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
        let (storage, origin) = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let storage = execution
                    .with_output_storage(|storage| {
                        storage.build_inline_prepared::<_, _, Infallible, 1>(
                            [capacity],
                            0,
                            |storage| {
                                let execution = storage.execution();
                                execution.run_unit(|| ())?;
                                Ok(execution
                                    .actions
                                    .context
                                    .parts
                                    .ordinary
                                    .storage
                                    .test_shared_probe()
                                    .expect("the builder owns real backing admission"))
                            },
                            |payload_probe, execution| {
                                let mut values = Vec::new();
                                values
                                    .try_reserve_exact(capacity.allocator_additional())
                                    .map_err(|_| StoreRuntimeError::AllocationFailed)?;
                                let actual =
                                    capacity.finish(values.len(), values.capacity()).unwrap();
                                execution.run_unit(|| values.push(7))?;
                                Ok((
                                    Payload {
                                        values,
                                        ledger: payload_probe,
                                        observed: Arc::clone(&observed),
                                        drops: Arc::clone(&drops),
                                    },
                                    actual,
                                ))
                            },
                        )
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)?;
                Ok((storage, execution.origin()))
            })
            .unwrap();
        let probe = operation.test_shared_probe();
        let actual = storage.as_ref().values.capacity() as u64;
        assert_eq!(storage.as_ref().values, [7]);
        assert_eq!(probe.current_live_bytes(), before + actual);
        if complete_first {
            let finished = operation
                .finish_output(Some((origin, storage)), None, test_final_progress(), || {
                    Ok(7)
                })
                .unwrap();
            assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
            assert!(!probe.is_available());
            assert_eq!(
                finished.resources.peak_live_bytes(),
                capacity.envelope_delta_bytes().unwrap()
            );
            let (storage, generation) = finished.output.unwrap();
            let storage = storage.into_inner();
            assert_eq!(generation, 7);
            assert_eq!(storage.values, [7]);
            assert_eq!(drops.load(Ordering::SeqCst), 0);
            drop(storage);
            assert_eq!(observed.load(Ordering::SeqCst), 0);
        } else {
            drop(storage);
            assert_eq!(observed.load(Ordering::SeqCst), before + actual);
            assert_eq!(probe.current_live_bytes(), before);
            let finished = operation
                .finish_without_output(None, test_final_progress())
                .unwrap();
            assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
            assert!(!probe.is_available());
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn output_reservations_cannot_grow_above_their_current_admitted_shape() {
    for shrink_first in [false, true] {
        let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
        let result =
            operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let baseline = execution
                    .actions
                    .context
                    .dimension_state(keys.dimension)?
                    .live_bytes();
                let mut reservation = execution.reserve(8)?;
                let admitted = if shrink_first {
                    execution.resize(&mut reservation, 4)?;
                    4
                } else {
                    8
                };
                let growth = if shrink_first { 8 } else { 9 };
                let rejected = execution
                    .resize(&mut reservation, growth)
                    .map_err(StoreRuntimeError::from);
                assert_eq!(
                    rejected,
                    Err(StoreRuntimeError::ConstructionInvariantUnverified)
                );
                assert_eq!(reservation.raw.bytes(), admitted);
                assert_eq!(
                    execution
                        .actions
                        .context
                        .dimension_state(keys.dimension)?
                        .live_bytes(),
                    baseline + admitted
                );
                reservation.release_storage(());
                assert_eq!(
                    execution
                        .actions
                        .context
                        .dimension_state(keys.dimension)?
                        .live_bytes(),
                    baseline
                );
                rejected
            });
        assert_eq!(
            result,
            Err(StoreRuntimeError::ConstructionInvariantUnverified)
        );
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        let work = finished.resources;
        assert_eq!((work.attempted_work(), work.consumed_work()), (0, 0));
        assert!(
            matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::Ledger)
        );
    }
}

fn run_builder_case(
    work_limit: u64,
    control: OperationControl<TestProgress, TestUnit>,
    body: impl FnOnce(&mut Storage<'_, '_>) -> Result<(), StoreRuntimeError<TestDimension>>,
) -> (Result<(), StoreRuntimeError<TestDimension>>, (u64, u64)) {
    let (mut operation, keys) = direct_operation(control, work_limit);
    let before = operation
        .dimension(keys.retained_dimension)
        .unwrap()
        .current_live_bytes();
    let mut counters = (0, 0);
    let mut probe = None;
    let result = operation.with_output_execution(|execution| {
        let result = execution.with_output_storage(body);
        probe = execution
            .actions
            .context
            .parts
            .ordinary
            .storage
            .test_shared_probe();
        counters = execution
            .actions
            .context
            .parts
            .work
            .counters(keys.work_dimension)
            .unwrap();
        result.map(|root| (root, execution.origin()))
    });
    let result = match result {
        Ok((root, origin)) => {
            let finished = operation
                .finish_output(Some((origin, root)), None, test_final_progress(), || Ok(7))
                .unwrap();
            assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
            assert_eq!(
                (
                    finished.resources.attempted_work(),
                    finished.resources.consumed_work()
                ),
                counters
            );
            let (root, generation) = finished.output.unwrap();
            assert_eq!(generation, 7);
            root.into_inner();
            Ok(())
        }
        Err(cause) => {
            assert_eq!(
                operation
                    .dimension(keys.retained_dimension)
                    .unwrap()
                    .current_live_bytes(),
                before
            );
            let finished = operation
                .finish_without_output(None, test_final_progress())
                .unwrap();
            assert!(finished.output.is_none());
            assert_eq!(
                (
                    finished.resources.attempted_work(),
                    finished.resources.consumed_work()
                ),
                counters
            );
            Err(cause)
        }
    };
    if let Some(probe) = probe {
        assert!(!probe.is_available());
    }
    (result, counters)
}

#[test]
fn inline_capacity_budget_rejection_does_not_enter_preparation_or_the_builder() {
    let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
    let envelope = capacity.envelope_delta_bytes().unwrap();
    let mut prepared = false;
    let mut built = false;
    let (result, counters) = run_builder_case(8, OperationControl::default(), |storage| {
        let execution = storage.execution();
        execution.actions.context.tighten_dimension_policy(
            execution.policy.retained_dimension,
            crate::DimensionPolicy::reservable_bytes(0, 0, envelope - 1),
        )?;
        storage
            .build_inline_prepared::<(), (), Infallible, 1>(
                [capacity],
                0,
                |_| {
                    prepared = true;
                    Ok(())
                },
                |(), _| {
                    built = true;
                    Ok(((), 0))
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)
    });
    assert!(!prepared);
    assert!(!built);
    assert!(matches!(result, Err(StoreRuntimeError::Ledger(
        crate::LedgerCause::LimitExceeded {
            dimension: TestDimension::RetainedBytes,
            class: crate::CounterClass::Live,
            value,
            limit,
        }
    )) if value == envelope && limit == envelope - 1));
    assert_eq!(counters, (0, 0));
}

#[test]
fn builder_work_rejection_keeps_the_actual_prefix_and_drops_prepared_before_refund() {
    struct Prepared<'a> {
        ledger: LedgerTestProbe<TestDimension>,
        dropped_at_bytes: &'a Cell<u64>,
    }
    impl Drop for Prepared<'_> {
        fn drop(&mut self) {
            self.dropped_at_bytes.set(self.ledger.current_live_bytes());
        }
    }

    let mut built = false;
    let mut completed = 0;
    let (result, counters) = run_builder_case(2, OperationControl::default(), |storage| {
        let execution = storage.execution();
        let dimension = execution.policy.retained_dimension;
        let before = execution
            .actions
            .context
            .dimension_state(dimension)
            .unwrap()
            .live_bytes();
        let dropped_at_bytes = Cell::new(0);
        let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
        let envelope = capacity.envelope_delta_bytes().unwrap();
        let result = storage.build_inline_prepared::<_, (), Infallible, 1>(
            [capacity],
            0,
            |storage| {
                let execution = storage.execution();
                Ok(Prepared {
                    ledger: execution
                        .actions
                        .context
                        .parts
                        .ordinary
                        .storage
                        .test_shared_probe()
                        .expect("the builder owns real backing admission"),
                    dropped_at_bytes: &dropped_at_bytes,
                })
            },
            |prepared, execution| {
                built = true;
                for _ in 0..5 {
                    execution.run_unit(|| completed += 1)?;
                }
                drop(prepared);
                Ok(((), 0))
            },
        );
        assert_eq!(dropped_at_bytes.get(), before + envelope);
        assert_eq!(
            storage
                .execution()
                .actions
                .context
                .dimension_state(dimension)
                .unwrap()
                .live_bytes(),
            before + envelope
        );
        result.map_err(StoreOutputStorageBuildError::into_runtime)
    });
    assert!(built);
    assert_eq!(completed, 2);
    assert_eq!(
        result,
        Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension: TestDimension::Work,
            class: crate::CounterClass::Attempted,
            value: 3,
            limit: 2,
        }))
    );
    assert_eq!(counters, (3, 2));
}

#[test]
fn builder_returned_semantic_rejection_counts_the_normally_returned_action() {
    let mut completed = 0;
    let (_, counters) = run_builder_case(u64::MAX, OperationControl::default(), |storage| {
        let execution = storage.execution();
        let dimension = execution.policy.retained_dimension;
        let before = execution
            .actions
            .context
            .dimension_state(dimension)
            .unwrap()
            .live_bytes();
        let capacity = CapacityPlan::for_type::<u8>(0, 0, 4).unwrap();
        let envelope = capacity.envelope_delta_bytes().unwrap();
        let error = storage
            .build_inline::<(), u8, 1>([capacity], 0, |execution| {
                for _ in 0..2 {
                    execution.run_unit(|| completed += 1)?;
                }
                execution
                    .run_unit(|| {
                        completed += 1;
                        Err::<(), _>(13)
                    })?
                    .map_err(StoreOutputStorageBuildError::Rejected)?;
                unreachable!()
            })
            .err()
            .unwrap();
        assert_eq!(error, StoreOutputStorageBuildError::Rejected(13));
        assert_eq!(
            storage
                .execution()
                .actions
                .context
                .dimension_state(dimension)
                .unwrap()
                .live_bytes(),
            before + envelope
        );
        Err(StoreRuntimeError::SuccessOutcomeRejected)
    });
    assert_eq!(completed, 3);
    assert_eq!(counters, (3, 3));
}

#[test]
fn prepared_construction_rejection_preserves_detail_and_product_graph_over_late_cancellation() {
    type BuildError = StoreOutputStorageBuildError<(u8, &'static str), TestDimension>;

    let token = CancellationToken::new();
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(CountedCancellation {
            token: token.clone(),
            polls: Arc::clone(&polls),
        }),
        8,
    );
    let before = operation
        .dimension(keys.retained_dimension)
        .unwrap()
        .current_live_bytes();
    let detail = (13, "invalid output shape");
    let mut prefix = Vec::new();
    let result = operation.with_output_execution::<_, BuildError>(|execution| {
        execution.with_output_storage(|storage| {
            storage.build_unique_prepared::<(), (), _, 0>(
                [],
                0,
                |storage| {
                    let execution = storage.execution();
                    execution.run_unit(|| prefix.push(11))?;
                    let rejected = execution.run_unit(|| {
                        prefix.push(17);
                        Err::<(), _>(detail)
                    })?;
                    let polls_before_rejection = polls.load(Ordering::SeqCst);
                    let rejected = rejected.map_err(|detail| execution.reject_construction(detail));
                    assert_eq!(
                        execution
                            .run_unit(|| prefix.push(23))
                            .map_err(StoreRuntimeError::from),
                        Err(StoreRuntimeError::ConstructionInvariantUnverified)
                    );
                    assert_eq!(polls.load(Ordering::SeqCst), polls_before_rejection);
                    rejected?;
                    unreachable!()
                },
                |(), _| panic!("a rejected preparation must not enter the builder"),
            )
        })
    });
    assert_eq!(result.err().unwrap(), BuildError::Rejected(detail));
    assert_eq!(prefix, [11, 17]);
    assert_eq!(
        operation
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        before
    );

    token.cancel();
    let mut generations = 0;
    let finished = operation
        .finish_output::<(), u64>(None, None, test_final_progress(), || {
            generations += 1;
            Ok(7)
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert_eq!(generations, 0);
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph && cause.code() == 0x544f_5554)
    );
    assert!(matches!(
        finished.control_cause,
        Some(crate::ControlCause::Cancelled { .. })
    ));
    assert_eq!(
        (
            finished.resources.attempted_work(),
            finished.resources.consumed_work()
        ),
        (2, 2)
    );
}

#[test]
fn builder_preparation_failure_does_not_attempt_any_writer_actions() {
    let mut built = false;
    let (_, counters) = run_builder_case(u64::MAX, OperationControl::default(), |storage| {
        storage
            .build_inline_prepared::<(), (), Infallible, 0>(
                [],
                0,
                |storage| {
                    storage.execution().run_unit(|| ())?;
                    Err(StoreRuntimeError::SuccessOutcomeRejected.into())
                },
                |(), _| {
                    built = true;
                    Ok(((), 0))
                },
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)
    });
    assert!(!built);
    assert_eq!(counters, (1, 1));
}

#[test]
fn builder_actions_share_original_work_and_stop_before_each_unaffordable_effect() {
    let (result, counters) = run_builder_case(0, OperationControl::default(), |storage| {
        storage
            .build_inline::<(), Infallible, 0>([], 0, |_| Ok(((), 0)))
            .map_err(StoreOutputStorageBuildError::into_runtime)
    });
    assert_eq!(result, Ok(()));
    assert_eq!(counters, (0, 0));

    let source = "包子";
    let capacity = CapacityPlan::for_type::<u8>(0, 0, source.len() + 1).unwrap();
    for (limit, expected_effects, expected_work) in [
        (0, 0, (1, 0)),
        (1, 1, (2, 1)),
        (2, 2, (3, 2)),
        (8, 3, (9, 3)),
        (9, 4, (10, 9)),
        (10, 5, (10, 10)),
    ] {
        let mut effects = Vec::new();
        let (result, counters) = run_builder_case(limit, OperationControl::default(), |storage| {
            storage.execution().run_unit(|| effects.push("outer"))?;
            let effects = &mut effects;
            storage
                .build_inline_prepared::<_, _, Infallible, 1>(
                    [capacity],
                    source.len() as u64,
                    move |storage| {
                        storage.execution().run_unit(|| effects.push("prepare"))?;
                        Ok(effects)
                    },
                    |effects, execution| {
                        assert_eq!(execution.consumed_work()?, 2);
                        let mut output = String::new();
                        output
                            .try_reserve_exact(capacity.allocator_additional())
                            .map_err(|_| StoreRuntimeError::AllocationFailed)?;
                        let actual = capacity.finish(0, output.capacity()).unwrap();
                        let text = execution.run_bounded(17, || {
                            effects.push("read");
                            source
                        })?;
                        execution.run_string_units(text.len() as u16, || {
                            output.push_str(text);
                            effects.push("copy");
                        })?;
                        execution.run_unit(|| {
                            output.push('!');
                            effects.push("finish");
                        })?;
                        Ok((output, actual))
                    },
                )
                .map(|output| assert_eq!(output, "包子!"))
                .map_err(StoreOutputStorageBuildError::into_runtime)
        });
        let expected = if limit == 10 {
            Ok(())
        } else {
            Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                dimension: TestDimension::Work,
                class: crate::CounterClass::Attempted,
                value: expected_work.0,
                limit,
            }))
        };
        assert_eq!(result, expected, "limit {limit}");
        assert_eq!(
            effects,
            ["outer", "prepare", "read", "copy", "finish"][..expected_effects],
            "limit {limit}"
        );
        assert_eq!(counters, expected_work, "limit {limit}");
    }
}

struct CountedCancellation {
    token: CancellationToken,
    polls: Arc<AtomicUsize>,
}

impl CancellationSignal for CountedCancellation {
    fn is_cancelled(&self) -> bool {
        self.polls.fetch_add(1, Ordering::SeqCst);
        self.token.is_cancelled()
    }
}

#[test]
fn string_spans_keep_byte_work_and_poll_before_exceeding_shared_control_credit() {
    for storage_builder in [false, true] {
        let token = CancellationToken::new();
        let control = OperationControl::default().with_cancellation(token.clone());
        let mut copied = 0;
        let (result, counters) = run_builder_case(u64::MAX, control, |storage| {
            if storage_builder {
                storage
                    .build_inline_prepared::<(), (), Infallible, 0>(
                        [],
                        384,
                        |storage| storage.execution().run_copy(1, || ()).map_err(Into::into),
                        |(), execution| {
                            for _ in 0..3 {
                                execution.run_string_units(128, || {
                                    copied += 128;
                                    token.cancel();
                                })?;
                            }
                            Ok(((), 0))
                        },
                    )
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            } else {
                let execution = storage.execution();
                execution.run_copy(1, || ())?;
                for _ in 0..3 {
                    execution.run_string_units(128, || {
                        copied += 128;
                        token.cancel();
                    })?;
                }
                Ok(())
            }
        });
        assert!(matches!(
            result,
            Err(StoreRuntimeError::Control(
                crate::ControlCause::Cancelled { .. }
            ))
        ));
        assert_eq!(copied, 128);
        assert_eq!(counters, (129, 129));
    }
}

#[test]
fn denied_string_span_never_copies_or_invents_a_completed_suffix() {
    for storage_builder in [false, true] {
        let mut copied = false;
        let (result, counters) = run_builder_case(3, OperationControl::default(), |storage| {
            if storage_builder {
                storage
                    .build_inline::<(), Infallible, 0>([], 4, |execution| {
                        execution.run_string_units(4, || copied = true)?;
                        Ok(((), 0))
                    })
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            } else {
                storage
                    .execution()
                    .run_string_units(4, || copied = true)
                    .map_err(Into::into)
            }
        });
        assert_eq!(
            result,
            Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                dimension: TestDimension::Work,
                class: crate::CounterClass::Attempted,
                value: 4,
                limit: 3,
            }))
        );
        assert!(!copied);
        assert_eq!(counters, (4, 0));
    }
}

#[test]
fn builder_cancellation_uses_the_invocations_shared_256_cost_credit() {
    for (cost, expected_prefix) in [(0, 256), (255, 1), (256, 0)] {
        let token = CancellationToken::new();
        let polls = Arc::new(AtomicUsize::new(0));
        let mut completed = 0;
        let control = OperationControl::default().with_cancellation(CountedCancellation {
            token: token.clone(),
            polls: Arc::clone(&polls),
        });
        let (result, counters) = run_builder_case(u64::MAX, control, |storage| {
            let result = storage.build_inline_prepared::<(), (), Infallible, 0>(
                [],
                0,
                |storage| {
                    if cost != 0 {
                        storage.execution().run_copy(cost, || token.cancel())?;
                    }
                    Ok(())
                },
                |(), execution| {
                    let before = polls.load(Ordering::SeqCst);
                    for _ in 0..600 {
                        if let Err(cause) = execution.run_unit(|| {
                            completed += 1;
                            token.cancel();
                        }) {
                            assert_eq!(polls.load(Ordering::SeqCst), before + 1);
                            return Err(cause.into());
                        }
                    }
                    panic!("cancelled builder reached every action");
                },
            );
            result.map_err(StoreOutputStorageBuildError::into_runtime)
        });
        assert!(matches!(
            result,
            Err(StoreRuntimeError::Control(
                crate::ControlCause::Cancelled { .. }
            ))
        ));
        assert_eq!(completed, expected_prefix);
        let preparation = u64::from(cost != 0);
        assert_eq!(
            counters,
            (expected_prefix + preparation, expected_prefix + preparation)
        );
    }
}

#[test]
fn builder_panics_and_cancellation_keep_prefix_and_drop_payload_before_refund() {
    struct PartialPayload<'a> {
        values: Vec<u8>,
        ledger: LedgerTestProbe<TestDimension>,
        dropped_at: &'a Cell<Option<(usize, u64)>>,
    }
    impl Drop for PartialPayload<'_> {
        fn drop(&mut self) {
            self.dropped_at
                .set(Some((self.values.len(), self.ledger.current_live_bytes())));
        }
    }

    for (in_preparation, prior_cancellation) in [(false, false), (true, false), (false, true)] {
        let token = CancellationToken::new();
        let (mut operation, keys) = direct_operation(
            OperationControl::default().with_cancellation(token.clone()),
            u64::MAX,
        );
        let baseline = operation
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes();
        let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
        let admitted_bytes = capacity.envelope_delta_bytes().unwrap();
        let dropped_at = Cell::new(None);
        let mut original_control = None;
        let mut completed = 0;
        let mut counters = (0, 0);
        let result =
            operation.with_output_execution::<(), StoreRuntimeError<TestDimension>>(|execution| {
                let built = execution.with_output_storage(|storage| {
                    storage.build_inline_prepared::<_, (), Infallible, 1>(
                        [capacity],
                        0,
                        |storage| {
                            let execution = storage.execution();
                            if prior_cancellation {
                                execution.run_copy(256, || token.cancel())?;
                            }
                            let mut partial = PartialPayload {
                                values: Vec::with_capacity(capacity.envelope_capacity()),
                                ledger: execution
                                    .actions
                                    .context
                                    .parts
                                    .ordinary
                                    .storage
                                    .test_shared_probe()
                                    .expect("the builder owns real backing admission"),
                                dropped_at: &dropped_at,
                            };
                            if in_preparation {
                                execution.run_unit(|| partial.values.push(11))?;
                                execution.run_unit::<()>(|| panic!("prepare action panic"))?;
                            }
                            Ok(partial)
                        },
                        |mut partial, execution| {
                            if prior_cancellation {
                                let cause = execution.run_unit(|| completed += 1).unwrap_err();
                                assert!(cause.control_cause().is_some());
                                let cause = StoreRuntimeError::from(cause);
                                original_control = Some(cause.clone());
                                return Err(cause.into());
                            }
                            for _ in 0..2 {
                                execution.run_unit(|| {
                                    partial.values.push(17);
                                    completed += 1;
                                })?;
                            }
                            execution.run_unit::<()>(|| panic!("builder action panic"))?;
                            unreachable!()
                        },
                    )
                });
                counters = execution
                    .actions
                    .context
                    .parts
                    .work
                    .counters(keys.work_dimension)
                    .unwrap();
                built
                    .map(drop)
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            });
        if prior_cancellation {
            assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
            assert_eq!(result.as_ref().err(), original_control.as_ref());
            assert_eq!(completed, 0);
            assert_eq!(counters, (1, 1));
        } else if in_preparation {
            assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
            assert_eq!(completed, 0);
            assert_eq!(counters, (2, 1));
        } else {
            assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
            assert_eq!(completed, 2);
            assert_eq!(counters, (3, 2));
        }
        let partial_items = if prior_cancellation {
            0
        } else if in_preparation {
            1
        } else {
            2
        };
        assert_eq!(
            dropped_at.get(),
            Some((partial_items, baseline + admitted_bytes))
        );
        let probe = operation.test_shared_probe();
        assert_eq!(probe.current_live_bytes(), baseline);
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
        assert!(!probe.is_available());
        let expected_class = if prior_cancellation {
            StorePreparationFailureClass::Control
        } else {
            StorePreparationFailureClass::ProductGraph
        };
        assert!(
            matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
            if cause.class() == expected_class)
        );
        if let Some(StoreRuntimeError::Control(cause)) = &original_control {
            assert_eq!(finished.control_cause.as_ref(), Some(cause));
        } else {
            assert_eq!(finished.control_cause, None);
        }
        let work = finished.resources;
        assert_eq!((work.attempted_work(), work.consumed_work()), counters);
    }
}
