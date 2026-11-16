use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOperation, TestOwner, TestProgress, TestUnit, direct_operation,
    test_final_progress,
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

type Execution<'a> = StoreOutputExecution<'a, TestOwner, TestProgress, TestUnit, TestDimension>;

#[test]
fn inline_storage_has_no_shared_header_allocation_or_size_ceiling() {
    let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
    let before = operation
        .dimension(keys.retained_dimension)
        .unwrap()
        .current_live_bytes();
    let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
    crate::retained::fail_next_final_owner_allocation();
    let storage = operation
        .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .try_retain_inline_storage::<_, Infallible, 1>([capacity], 1, 0, |control| {
                    let mut bytes = Vec::<u8>::new();
                    bytes
                        .try_reserve_exact(capacity.allocator_additional())
                        .map_err(|_| StoreRuntimeError::AllocationFailed)?;
                    let actual = capacity.finish(bytes.len(), bytes.capacity()).unwrap();
                    control.run_unit(|| bytes.push(7))?;
                    Ok(((bytes, [11_u8; 4096]), actual))
                })
                .map_err(StoreOutputStorageBuildError::into_runtime)
        })
        .unwrap();
    let probe = operation.test_shared_probe();
    let actual = storage.as_ref().0.capacity() as u64;
    assert_eq!(storage.as_ref().0.as_slice(), &[7]);
    assert_eq!(storage.as_ref().1, [11; 4096]);
    assert_eq!(probe.current_live_bytes(), before + actual);
    // Inline construction must leave the next real shared-header allocation failure armed.
    let shared =
        operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
            execution
                .try_retain_storage::<(), Infallible, 0>([], 0, 0, |_| Ok(((), 0)))
                .map_err(StoreOutputStorageBuildError::into_runtime)
        });
    assert!(matches!(shared, Err(StoreRuntimeError::AllocationFailed)));
    assert_eq!(probe.current_live_bytes(), before + actual);
    drop(storage);
    assert_eq!(probe.current_live_bytes(), before);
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
                    .try_retain_inline_storage_prepared::<_, _, Infallible, 1>(
                        [capacity],
                        1,
                        0,
                        |execution| {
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
                        |payload_probe, control| {
                            let mut values = Vec::new();
                            values
                                .try_reserve_exact(capacity.allocator_additional())
                                .map_err(|_| StoreRuntimeError::AllocationFailed)?;
                            let actual = capacity.finish(values.len(), values.capacity()).unwrap();
                            control.run_unit(|| values.push(7))?;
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
            assert_eq!(generation, 7);
            assert_eq!(storage.as_ref().values, [7]);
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
fn shared_output_budget_follows_the_last_alias_before_operation_completion() {
    fn live(operation: &mut TestOperation, dimension: usize) -> u64 {
        operation
            .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|context| {
                Ok(context.dimension_state(dimension)?.live_bytes())
            })
            .unwrap()
    }

    fn build(
        execution: &mut Execution<'_>,
    ) -> Result<SharedRetainedStorage<Vec<u8>>, StoreRuntimeError<TestDimension>> {
        let capacity = CapacityPlan::for_type::<u8>(0, 0, 128).unwrap();
        execution
            .try_retain_storage::<_, Infallible, 1>([capacity], 1, 0, |control| {
                let mut bytes = Vec::new();
                bytes
                    .try_reserve_exact(capacity.allocator_additional())
                    .map_err(|_| StoreRuntimeError::AllocationFailed)?;
                let actual = capacity.finish(bytes.len(), bytes.capacity()).unwrap();
                control.run_unit(|| bytes.push(7))?;
                Ok((bytes, actual))
            })
            .map_err(StoreOutputStorageBuildError::into_runtime)
    }

    for release_alias_before_retry in [false, true] {
        let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
        let storage = operation.with_output_execution(build).unwrap();
        let bytes = live(&mut operation, keys.retained_dimension);
        assert!(bytes > 128);
        operation
            .with_exclusive_execution::<_, StoreRuntimeError<TestDimension>>(|context| {
                context.tighten_dimension_policy(
                    keys.retained_dimension,
                    crate::DimensionPolicy::reservable_bytes(0, 0, bytes),
                )
            })
            .unwrap();
        let alias = operation
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                execution.try_share_storage(&storage)
            })
            .unwrap();
        assert!(std::ptr::eq(storage.as_ref(), alias.as_ref()));
        drop(storage);
        assert_eq!(alias.as_ref().as_slice(), &[7]);
        assert_eq!(
            live(&mut operation, keys.retained_dimension),
            bytes,
            "a live alias must retain the allocation's operation budget"
        );
        if release_alias_before_retry {
            drop(alias);
            assert_eq!(live(&mut operation, keys.retained_dimension), 0);
            let replacement = operation.with_output_execution(build).unwrap();
            assert_eq!(replacement.as_ref().as_slice(), &[7]);
            assert_eq!(live(&mut operation, keys.retained_dimension), bytes);
            drop(replacement);
            assert_eq!(live(&mut operation, keys.retained_dimension), 0);
        } else {
            let before_work = operation.dimension(keys.work_dimension);
            let error = operation
                .with_output_execution(build)
                .err()
                .expect("a live alias exhausts the output budget");
            assert!(
                matches!(error, StoreRuntimeError::Ledger(
                    crate::LedgerCause::LimitExceeded {
                        dimension: TestDimension::RetainedBytes,
                        class: crate::CounterClass::Live,
                        value,
                        limit,
                    }
                ) if value == bytes * 2 && limit == bytes),
                "{error:?}"
            );
            assert_eq!(operation.dimension(keys.work_dimension), before_work);
            assert_eq!(alias.as_ref().as_slice(), &[7]);
            assert_eq!(
                operation
                    .dimension(keys.retained_dimension)
                    .unwrap()
                    .current_live_bytes(),
                bytes
            );
            drop(alias);
            assert_eq!(
                operation
                    .dimension(keys.retained_dimension)
                    .unwrap()
                    .current_live_bytes(),
                0
            );
        }
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert_eq!(finished.resources.peak_live_bytes(), bytes);
        let work = finished.resources;
        let expected_work = if release_alias_before_retry { 2 } else { 1 };
        assert_eq!(
            (work.attempted_work(), work.consumed_work()),
            (expected_work, expected_work)
        );
        if release_alias_before_retry {
            assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        } else {
            assert!(
                matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Ledger)
            );
        }
    }
}

#[test]
fn output_reservations_cannot_grow_above_their_current_admitted_shape() {
    for shrink_first in [false, true] {
        let (mut operation, keys) = direct_operation(OperationControl::default(), 8);
        let result =
            operation.with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                let observation = execution
                    .actions
                    .context
                    .storage_observation(keys.dimension)?;
                let baseline = observation.live_bytes(&execution.actions.context);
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
                    observation.live_bytes(&execution.actions.context),
                    baseline + admitted
                );
                reservation.release_storage(());
                assert_eq!(observation.live_bytes(&execution.actions.context), baseline);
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
    body: impl FnOnce(&mut Execution<'_>) -> Result<(), StoreRuntimeError<TestDimension>>,
) -> (Result<(), StoreRuntimeError<TestDimension>>, (u64, u64)) {
    let (mut operation, keys) = direct_operation(control, work_limit);
    let before = operation
        .dimension(keys.retained_dimension)
        .unwrap()
        .current_live_bytes();
    let mut counters = (0, 0);
    let mut probe = None;
    let result = operation.with_output_execution(|execution| {
        let result = body(execution);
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
        result
    });
    assert_eq!(
        operation
            .dimension(keys.retained_dimension)
            .unwrap()
            .current_live_bytes(),
        before
    );
    drop(operation);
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
    let (result, counters) = run_builder_case(8, OperationControl::default(), |execution| {
        execution.actions.context.tighten_dimension_policy(
            execution.policy.retained_dimension,
            crate::DimensionPolicy::reservable_bytes(0, 0, envelope - 1),
        )?;
        execution
            .try_retain_inline_storage_prepared::<(), (), Infallible, 1>(
                [capacity],
                1,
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
            .map(drop)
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
fn builder_upfront_budget_rejection_records_the_plan_before_running_the_builder() {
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
    let (result, counters) = run_builder_case(2, OperationControl::default(), |execution| {
        let dimension = execution.policy.retained_dimension;
        let before = execution
            .actions
            .context
            .dimension_state(dimension)
            .unwrap()
            .live_bytes();
        let dropped_at_bytes = Cell::new(0);
        let result = execution.try_retain_storage_prepared::<_, (), Infallible, 0>(
            [],
            5,
            0,
            |execution| {
                Ok(Prepared {
                    ledger: execution
                        .actions
                        .context
                        .parts
                        .ordinary
                        .storage
                        .test_shared_probe()
                        .expect("the builder owns real header admission"),
                    dropped_at_bytes: &dropped_at_bytes,
                })
            },
            |_, _| {
                built = true;
                Ok(((), 0))
            },
        );
        let header = SharedRetainedStorage::<()>::header_bytes().unwrap();
        assert_eq!(dropped_at_bytes.get(), before + header);
        assert_eq!(
            execution
                .actions
                .context
                .dimension_state(dimension)
                .unwrap()
                .live_bytes(),
            before
        );
        result
            .map(drop)
            .map_err(StoreOutputStorageBuildError::into_runtime)
    });
    assert!(!built);
    assert!(matches!(result, Err(StoreRuntimeError::Ledger(_))));
    assert_eq!(counters, (5, 0));
}

#[test]
fn builder_returned_rejection_keeps_planned_attempts_and_only_the_returned_prefix() {
    let mut completed = 0;
    let (_, counters) = run_builder_case(u64::MAX, OperationControl::default(), |execution| {
        let dimension = execution.policy.retained_dimension;
        let before = execution
            .actions
            .context
            .dimension_state(dimension)
            .unwrap()
            .live_bytes();
        let error = execution
            .try_retain_storage::<(), u8, 0>([], 5, 0, |control| {
                for _ in 0..2 {
                    control.run_unit(|| completed += 1)?;
                }
                Err(StoreOutputStorageBuildError::Rejected(13))
            })
            .err()
            .unwrap();
        assert_eq!(error, StoreOutputStorageBuildError::Rejected(13));
        assert_eq!(
            execution
                .actions
                .context
                .dimension_state(dimension)
                .unwrap()
                .live_bytes(),
            before
        );
        Err(StoreRuntimeError::SuccessOutcomeRejected)
    });
    assert_eq!(completed, 2);
    assert_eq!(counters, (5, 2));
}

#[test]
fn builder_caught_action_panic_cannot_resume_or_publish() {
    for retry in [true, false] {
        let mut retried = false;
        let (result, counters) =
            run_builder_case(u64::MAX, OperationControl::default(), |execution| {
                execution
                    .try_retain_storage::<(), Infallible, 0>([], 2, 0, |control| {
                        control.run_unit(|| ())?;
                        let caught = catch_unwind(AssertUnwindSafe(|| {
                            let _ = control.run_unit::<()>(|| panic!("caught builder action"));
                        }));
                        assert!(caught.is_err());
                        if retry {
                            let _ = control.run_unit(|| retried = true);
                        }
                        Ok(((), 0))
                    })
                    .map(drop)
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            });
        assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
        assert!(!retried);
        assert_eq!(counters, (2, 1));
    }
}

#[test]
fn builder_preparation_failure_does_not_admit_the_build_envelope() {
    let mut built = false;
    let (_, counters) = run_builder_case(u64::MAX, OperationControl::default(), |execution| {
        execution
            .try_retain_storage_prepared::<(), (), Infallible, 0>(
                [],
                5,
                0,
                |execution| {
                    execution.run_unit(|| ())?;
                    Err(StoreRuntimeError::SuccessOutcomeRejected)
                },
                |(), _| {
                    built = true;
                    Ok(((), 0))
                },
            )
            .map(drop)
            .map_err(StoreOutputStorageBuildError::into_runtime)
    });
    assert!(!built);
    assert_eq!(counters, (1, 1));
}

#[test]
fn builder_preserves_exact_zero_and_string_bounds_after_preparation_singletons() {
    for (work, strings, units, string_units, expected) in [
        (0, 0, 0, 0, None),
        (
            0,
            0,
            1,
            0,
            Some(StoreRuntimeError::ObservedWorkExceedsAdmitted),
        ),
        (2, 0, 1, 0, Some(StoreRuntimeError::ObservedWorkIncomplete)),
        (
            1,
            0,
            2,
            0,
            Some(StoreRuntimeError::ObservedWorkExceedsAdmitted),
        ),
        (2, 1, 2, 0, Some(StoreRuntimeError::ObservedWorkIncomplete)),
        (
            1,
            0,
            0,
            1,
            Some(StoreRuntimeError::ObservedWorkExceedsAdmitted),
        ),
        (2, 1, 1, 1, None),
        (4, 4, 0, 4, None),
        (
            4,
            3,
            0,
            4,
            Some(StoreRuntimeError::ObservedWorkExceedsAdmitted),
        ),
        (
            3,
            3,
            0,
            4,
            Some(StoreRuntimeError::ObservedWorkExceedsAdmitted),
        ),
        (4, 4, 0, 3, Some(StoreRuntimeError::ObservedWorkIncomplete)),
    ] {
        let mut completed = 0;
        let (result, counters) =
            run_builder_case(u64::MAX, OperationControl::default(), |execution| {
                execution.run_unit(|| ())?;
                execution
                    .try_retain_storage_prepared::<(), (), Infallible, 0>(
                        [],
                        work,
                        strings,
                        |execution| execution.run_unit(|| ()).map_err(Into::into),
                        |(), control| {
                            for _ in 0..units {
                                control.run_unit(|| completed += 1)?;
                            }
                            if string_units != 0 {
                                control.run_string_units(string_units, || {
                                    completed += u64::from(string_units);
                                })?;
                            }
                            Ok(((), 0))
                        },
                    )
                    .map(drop)
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            });
        assert_eq!(result.err(), expected);
        assert_eq!(counters, (2 + work, 2 + completed));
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
    for retained_factory in [false, true] {
        let token = CancellationToken::new();
        let control = OperationControl::default().with_cancellation(token.clone());
        let mut copied = 0;
        let (result, counters) = run_builder_case(u64::MAX, control, |execution| {
            if retained_factory {
                execution
                    .try_retain_storage_prepared::<(), (), Infallible, 0>(
                        [],
                        384,
                        384,
                        |execution| execution.run_copy(1, || ()).map_err(Into::into),
                        |(), control| {
                            for _ in 0..3 {
                                control.run_string_units(128, || {
                                    copied += 128;
                                    token.cancel();
                                })?;
                            }
                            Ok(((), 0))
                        },
                    )
                    .map(drop)
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            } else {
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
        assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
        assert_eq!(copied, 128);
        assert_eq!(counters, (if retained_factory { 385 } else { 129 }, 129));
    }
}

#[test]
fn denied_string_span_never_copies_or_invents_a_completed_suffix() {
    for retained_factory in [false, true] {
        let mut copied = false;
        let (result, counters) = run_builder_case(3, OperationControl::default(), |execution| {
            if retained_factory {
                execution
                    .try_retain_storage::<(), Infallible, 0>([], 4, 4, |control| {
                        control.run_string_units(4, || copied = true)?;
                        Ok(((), 0))
                    })
                    .map(drop)
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            } else {
                execution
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
        let (result, counters) = run_builder_case(u64::MAX, control, |execution| {
            let result = execution.try_retain_storage_prepared::<(), (), Infallible, 0>(
                [],
                600,
                0,
                |execution| {
                    if cost != 0 {
                        execution.run_copy(cost, || token.cancel())?;
                    }
                    Ok(())
                },
                |(), control| {
                    let before = polls.load(Ordering::SeqCst);
                    for _ in 0..600 {
                        if let Err(cause) = control.run_unit(|| {
                            completed += 1;
                            token.cancel();
                        }) {
                            let later = control.run_unit(|| completed += 1).unwrap_err();
                            assert_eq!(cause, later);
                            assert_eq!(polls.load(Ordering::SeqCst), before + 1);
                            return Err(cause.into());
                        }
                    }
                    panic!("cancelled builder exhausted its full plan");
                },
            );
            result
                .map(drop)
                .map_err(StoreOutputStorageBuildError::into_runtime)
        });
        assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
        assert_eq!(completed, expected_prefix);
        let preparation = u64::from(cost != 0);
        assert_eq!(counters, (600 + preparation, expected_prefix + preparation));
    }
}

#[test]
fn builder_panics_preserve_the_completed_prefix_and_drop_payload_before_refund() {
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
        let admitted_bytes = SharedRetainedStorage::<()>::header_bytes().unwrap()
            + capacity.envelope_delta_bytes().unwrap();
        let dropped_at = Cell::new(None);
        let mut original_control = None;
        let mut completed = 0;
        let mut counters = (0, 0);
        let result =
            operation.with_output_execution::<(), StoreRuntimeError<TestDimension>>(|execution| {
                let built = execution.try_retain_storage_prepared::<_, (), Infallible, 1>(
                    [capacity],
                    5,
                    0,
                    |execution| {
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
                    |mut partial, control| {
                        if prior_cancellation {
                            let cause = control.run_unit(|| completed += 1).unwrap_err();
                            assert!(cause.control_cause().is_some());
                            original_control = Some(StoreRuntimeError::from(cause));
                            panic!("builder panic after its original control rejection");
                        }
                        for _ in 0..2 {
                            control.run_unit(|| {
                                partial.values.push(17);
                                completed += 1;
                            })?;
                        }
                        control.run_unit::<()>(|| panic!("builder action panic"))?;
                        unreachable!()
                    },
                );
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
            assert_eq!(counters, (6, 1));
        } else if in_preparation {
            assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
            assert_eq!(completed, 0);
            assert_eq!(counters, (2, 1));
        } else {
            assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
            assert_eq!(completed, 2);
            assert_eq!(counters, (5, 2));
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
