use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOperation, TestOwner, TestProgress, TestUnit, direct_limits,
    direct_operation, execution_policy, test_account, test_factory, test_final_progress,
};
use crate::{
    CancellationSignal, CancellationToken, CapacityPlan, OperationControl, PhysicalStorageAccount,
    StorePreparationFailureClass, StoreTerminalCause,
};
use std::convert::Infallible;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

type Execution<'a> = StoreOutputExecution<'a, TestOwner, TestProgress, TestUnit, TestDimension>;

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
                Ok((bytes, actual, 1))
            })
            .map_err(StoreOutputStorageBuildError::into_runtime)
    }

    for release_alias_before_retry in [false, true] {
        let factory = test_factory();
        let (mut source, keys) =
            direct_operation(OperationControl::default(), test_account(&factory), 8);
        let output = source
            .with_output_execution::<_, StoreRuntimeError<TestDimension>>(|execution| {
                Ok((execution.origin(), build(execution)?))
            })
            .unwrap();
        let published = source
            .finish_output(Some(output), None, test_final_progress(), || Ok(()))
            .unwrap();
        let (source_storage, (), lineage) = published.output.unwrap();
        drop(published.snapshot);
        let mut operation = TestOperation::try_new_derived(
            OperationControl::default(),
            direct_limits(8),
            &lineage,
            execution_policy(keys),
        )
        .unwrap();
        let storage = operation
            .with_output_execution_from(&lineage, build)
            .unwrap();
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
            .with_output_execution_from::<_, StoreRuntimeError<TestDimension>>(
                &lineage,
                |execution| execution.try_share_storage(&storage),
            )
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
            let replacement = operation
                .with_output_execution_from(&lineage, build)
                .unwrap();
            assert_eq!(replacement.as_ref().as_slice(), &[7]);
            drop(replacement);
            assert_eq!(live(&mut operation, keys.retained_dimension), 0);
        } else {
            let result = operation.with_output_execution_from(&lineage, build);
            let error = result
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
            assert_eq!(alias.as_ref().as_slice(), &[7]);
            drop(alias);
        }
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
        assert_eq!(finished.snapshot.as_ref().active_reservations(), 0);
        if release_alias_before_retry {
            assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        } else {
            assert!(
                matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
                if cause.class() == StorePreparationFailureClass::Ledger)
            );
        }
        drop((finished, source_storage, lineage));
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

fn run_factory_case(
    work_limit: u64,
    control: OperationControl<TestProgress, TestUnit>,
    body: impl FnOnce(
        &mut Execution<'_>,
        &PhysicalStorageAccount,
    ) -> Result<(), StoreRuntimeError<TestDimension>>,
) -> (
    Result<(), StoreRuntimeError<TestDimension>>,
    (u64, u64, u64),
) {
    let factory = test_factory();
    let (mut operation, keys) = direct_operation(control, test_account(&factory), work_limit);
    let before = operation.account().snapshot();
    let mut counters = (0, 0, 0);
    let result = operation.with_output_execution(|execution| {
        let account = execution.actions.context.parts.account;
        let result = body(execution, account);
        counters = execution
            .actions
            .context
            .parts
            .work
            .counters(keys.work_dimension)
            .unwrap();
        execution
            .actions
            .context
            .parts
            .work
            .check_quiescent()
            .expect("the factory must resolve its original producer envelope");
        result
    });
    let after = operation.account().snapshot();
    assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
    assert_eq!(
        after.live_retained_allocations(),
        before.live_retained_allocations()
    );
    drop(operation);
    assert_eq!(factory.snapshot().live_accounts(), 0);
    (result, counters)
}

#[test]
fn factory_upfront_budget_rejection_records_the_plan_before_running_the_builder() {
    struct Prepared<'a> {
        account: &'a PhysicalStorageAccount,
        dropped_at_bytes: &'a Cell<u64>,
    }
    impl Drop for Prepared<'_> {
        fn drop(&mut self) {
            self.dropped_at_bytes
                .set(self.account.snapshot().live_retained_bytes());
        }
    }

    let mut built = false;
    let (result, counters) =
        run_factory_case(2, OperationControl::default(), |execution, account| {
            let before = account.snapshot();
            let dropped_at_bytes = Cell::new(0);
            let result = execution.try_retain_storage_prepared::<_, (), Infallible, 0>(
                [],
                5,
                0,
                |_| {
                    Ok(Prepared {
                        account,
                        dropped_at_bytes: &dropped_at_bytes,
                    })
                },
                |_, _| {
                    built = true;
                    Ok(((), 0, 0))
                },
            );
            assert!(dropped_at_bytes.get() > before.live_retained_bytes());
            assert_eq!(
                account.snapshot().live_retained_allocations(),
                before.live_retained_allocations()
            );
            result
                .map(drop)
                .map_err(StoreOutputStorageBuildError::into_runtime)
        });
    assert!(!built);
    assert!(matches!(result, Err(StoreRuntimeError::Ledger(_))));
    assert_eq!(counters, (5, 0, 0));
}

#[test]
fn factory_returned_rejection_keeps_planned_attempts_and_only_the_returned_prefix() {
    let mut completed = 0;
    let (_, counters) = run_factory_case(
        u64::MAX,
        OperationControl::default(),
        |execution, account| {
            let before = account.snapshot();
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
                account.snapshot().live_retained_bytes(),
                before.live_retained_bytes()
            );
            Err(StoreRuntimeError::SuccessOutcomeRejected)
        },
    );
    assert_eq!(completed, 2);
    assert_eq!(counters, (5, 2, 0));
}

#[test]
fn factory_caught_action_panic_cannot_resume_or_publish() {
    for retry in [true, false] {
        let mut retried = false;
        let (result, counters) =
            run_factory_case(u64::MAX, OperationControl::default(), |execution, _| {
                execution
                    .try_retain_storage::<(), Infallible, 0>([], 2, 0, |control| {
                        control.run_unit(|| ())?;
                        let caught = catch_unwind(AssertUnwindSafe(|| {
                            let _ = control.run_unit::<()>(|| panic!("caught factory action"));
                        }));
                        assert!(caught.is_err());
                        if retry {
                            let _ = control.run_unit(|| retried = true);
                        }
                        Ok(((), 0, 0))
                    })
                    .map(drop)
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            });
        assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
        assert!(!retried);
        assert_eq!(counters, (2, 1, 0));
    }
}

#[test]
fn factory_preparation_failure_does_not_admit_the_build_envelope() {
    let mut built = false;
    let (_, counters) = run_factory_case(u64::MAX, OperationControl::default(), |execution, _| {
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
                    Ok(((), 0, 0))
                },
            )
            .map(drop)
            .map_err(StoreOutputStorageBuildError::into_runtime)
    });
    assert!(!built);
    assert_eq!(counters, (1, 1, 0));
}

#[test]
fn factory_preserves_exact_zero_and_string_bounds_after_preparation_singletons() {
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
    ] {
        let mut completed = 0;
        let (result, counters) =
            run_factory_case(u64::MAX, OperationControl::default(), |execution, _| {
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
                            for _ in 0..string_units {
                                control.run_string_unit(|| completed += 1)?;
                            }
                            Ok(((), 0, 0))
                        },
                    )
                    .map(drop)
                    .map_err(StoreOutputStorageBuildError::into_runtime)
            });
        assert_eq!(result.err(), expected);
        assert_eq!(counters, (2 + work, 2 + completed, 0));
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
fn factory_cancellation_uses_the_invocations_shared_256_cost_credit() {
    for (cost, expected_prefix) in [(0, 256), (255, 1), (256, 0)] {
        let token = CancellationToken::new();
        let polls = Arc::new(AtomicUsize::new(0));
        let mut completed = 0;
        let control = OperationControl::default().with_cancellation(CountedCancellation {
            token: token.clone(),
            polls: Arc::clone(&polls),
        });
        let (result, counters) = run_factory_case(u64::MAX, control, |execution, _| {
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
                    panic!("cancelled factory exhausted its full plan");
                },
            );
            result
                .map(drop)
                .map_err(StoreOutputStorageBuildError::into_runtime)
        });
        assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
        assert_eq!(completed, expected_prefix);
        let preparation = u64::from(cost != 0);
        assert_eq!(
            counters,
            (600 + preparation, expected_prefix + preparation, 0)
        );
    }
}

#[test]
fn factory_panics_release_pending_without_completing_the_panicking_action() {
    struct PartialPayload<'a> {
        values: Vec<u8>,
        account: &'a PhysicalStorageAccount,
        dropped_at: &'a Cell<Option<(usize, u64, u64)>>,
    }
    impl Drop for PartialPayload<'_> {
        fn drop(&mut self) {
            let snapshot = self.account.snapshot();
            self.dropped_at.set(Some((
                self.values.len(),
                snapshot.live_retained_bytes(),
                snapshot.live_retained_allocations(),
            )));
        }
    }

    for (in_preparation, prior_cancellation) in [(false, false), (true, false), (false, true)] {
        let factory = test_factory();
        let token = CancellationToken::new();
        let (mut operation, keys) = direct_operation(
            OperationControl::default().with_cancellation(token.clone()),
            test_account(&factory),
            u64::MAX,
        );
        let baseline = operation.account().snapshot();
        let capacity = CapacityPlan::for_type::<u8>(0, 0, 3).unwrap();
        let admitted_bytes = crate::retained::SharedRetainedStorage::<()>::header_bytes().unwrap()
            + capacity.envelope_delta_bytes().unwrap();
        let dropped_at = Cell::new(None);
        let mut original_control = None;
        let mut completed = 0;
        let mut counters = (0, 0, 0);
        let result =
            operation.with_output_execution::<(), StoreRuntimeError<TestDimension>>(|execution| {
                let account = execution.actions.context.parts.account;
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
                            account,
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
                            panic!("factory panic after its original control rejection");
                        }
                        for _ in 0..2 {
                            control.run_unit(|| {
                                partial.values.push(17);
                                completed += 1;
                            })?;
                        }
                        control.run_unit::<()>(|| panic!("factory action panic"))?;
                        unreachable!()
                    },
                );
                execution
                    .actions
                    .context
                    .parts
                    .work
                    .check_quiescent()
                    .expect("caught panic must release the original pending work");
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
            assert_eq!(counters, (6, 1, 0));
        } else if in_preparation {
            assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
            assert_eq!(completed, 0);
            assert_eq!(counters, (2, 1, 0));
        } else {
            assert_eq!(result, Err(StoreRuntimeError::BuilderPanicked));
            assert_eq!(completed, 2);
            assert_eq!(counters, (5, 2, 0));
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
            Some((
                partial_items,
                baseline.live_retained_bytes() + admitted_bytes,
                baseline.live_retained_allocations() + 2,
            ))
        );
        let after = operation.account().snapshot();
        assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        let finished = operation
            .finish_without_output(None, test_final_progress())
            .unwrap();
        assert!(finished.output.is_none());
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
        let work = finished
            .snapshot
            .as_ref()
            .dimension(keys.work_dimension)
            .unwrap();
        assert_eq!(
            (work.attempted(), work.consumed()),
            (counters.0, counters.1)
        );
        assert_eq!(finished.snapshot.as_ref().current_live_bytes(), 0);
        assert_eq!(finished.snapshot.as_ref().active_reservations(), 0);
        drop(finished);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}
