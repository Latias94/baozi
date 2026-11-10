use super::*;
use crate::concrete_store::tests::{
    TestKeys, TestOwner, TestProgress, TestUnit, test_account, test_factory, test_operation_plan,
};
use crate::{CancellationSignal, CancellationToken, OperationControl, PhysicalStorageAccount};
use std::convert::Infallible;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

type Execution<'a> = StoreOutputExecution<'a, TestOwner, TestProgress, TestUnit>;

fn policy(keys: TestKeys) -> StoreOutputPolicy {
    StoreOutputPolicy {
        phase: keys.phase,
        work_dimension: keys.work_dimension,
        scratch_dimension: keys.dimension,
        retained_dimension: keys.dimension,
        output_dimension: keys.dimension,
        evidence_dimension: keys.dimension,
        semantic_bytes_dimension: None,
    }
}

fn run_factory_case(
    work_limit: u64,
    control: OperationControl<TestProgress, TestUnit>,
    body: impl FnOnce(&mut Execution<'_>, &PhysicalStorageAccount) -> Result<(), StoreRuntimeError>,
) -> (Result<(), StoreRuntimeError>, (u64, u64, u64)) {
    let account = test_account(&test_factory());
    let mut root = StoreInvocationRoot::<TestOwner, TestProgress, TestUnit>::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, work_limit, work_limit, 1);
    let mut operation =
        RetainedStoreOperation::try_start(&mut root, control, ledger, &account, start).unwrap();
    let mut counters = (0, 0, 0);
    let result = operation.with_output_execution(policy(keys), None, |execution| {
        let result = body(execution, &account);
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
    drop(operation.prepare_minimal_fallback(29).unwrap());
    drop(root);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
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
    for (in_preparation, prior_cancellation) in [(false, false), (true, false), (false, true)] {
        let account = test_account(&test_factory());
        let token = CancellationToken::new();
        let mut root = StoreInvocationRoot::<TestOwner, TestProgress, TestUnit>::new();
        let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        let mut operation = RetainedStoreOperation::try_start(
            &mut root,
            OperationControl::default().with_cancellation(token.clone()),
            ledger,
            &account,
            start,
        )
        .unwrap();
        let mut completed = 0;
        let mut counters = (0, 0, 0);
        let result = operation.with_output_execution::<(), StoreRuntimeError>(
            policy(keys),
            None,
            |execution| {
                let built = execution.try_retain_storage_prepared::<(), (), Infallible, 0>(
                    [],
                    5,
                    0,
                    |execution| {
                        if prior_cancellation {
                            execution.run_copy(256, || token.cancel())?;
                        }
                        if in_preparation {
                            execution.run_unit(|| ())?;
                            execution.run_unit::<()>(|| panic!("prepare action panic"))?;
                        }
                        Ok(())
                    },
                    |(), control| {
                        if prior_cancellation {
                            let cause = control.run_unit(|| completed += 1).unwrap_err();
                            assert!(cause.control_cause().is_some());
                            panic!("factory panic after its original control rejection");
                        }
                        for _ in 0..2 {
                            control.run_unit(|| completed += 1)?;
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
            },
        );
        if prior_cancellation {
            assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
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
        assert!(account.snapshot().poisoned());
        let retained = account.snapshot().live_retained_allocations();
        drop(operation);
        drop(root);
        assert!(account.snapshot().poisoned());
        assert!(account.snapshot().live_retained_allocations() <= retained);
    }
}
