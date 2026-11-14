//! Host-boundary probes borrow the actual Direct operation and its original ledger.
use super::*;
use crate::concrete_store::tests::{
    TestDimension, TestOperation, direct_operation, test_final_progress,
};
use crate::{CancellationSignal, CancellationToken, OperationControl};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct HostPolls(Arc<AtomicUsize>, CancellationToken);

impl CancellationSignal for HostPolls {
    fn is_cancelled(&self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        self.1.is_cancelled()
    }
}

#[derive(Clone, Copy)]
struct HostStorageKeys {
    dimension: usize,
    missing_dimension: usize,
}

fn with_operation(body: impl FnOnce(&mut TestOperation, usize, &AtomicUsize, HostStorageKeys)) {
    with_cancellable_operation(CancellationToken::new(), body);
}

fn with_cancellable_operation(
    cancellation: CancellationToken,
    body: impl FnOnce(&mut TestOperation, usize, &AtomicUsize, HostStorageKeys),
) {
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default().with_cancellation(HostPolls(Arc::clone(&polls), cancellation)),
        512,
    );
    let dimensions = [keys.dimension, keys.retained_dimension];
    let baseline = dimensions.map(|dimension| {
        operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(dimension)
            .unwrap()
            .current_live_bytes()
    });
    body(
        &mut operation,
        keys.work_dimension,
        &polls,
        HostStorageKeys {
            dimension: keys.dimension,
            missing_dimension: keys.unregistered_dimension,
        },
    );
    let after = dimensions.map(|dimension| {
        operation
            .raw
            .as_ref()
            .unwrap()
            .dimension(dimension)
            .unwrap()
            .current_live_bytes()
    });
    assert_eq!(after, baseline);
}

#[test]
fn copy_actions_reject_invalid_cost_before_admitting_work() {
    for max_cost in [0, 257] {
        with_operation(|operation, key, _polls, _storage| {
            let mut context = bind_invocation_context(
                operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
                None,
            );
            let mut pending = None;
            context.run_copy_unit(key, &mut pending, 1, || ()).unwrap();
            let before = context.work_counters(key).unwrap();
            let executed = Cell::new(false);
            assert!(matches!(
                context.run_copy_unit(key, &mut pending, max_cost, || executed.set(true)),
                Err(StoreRuntimeError::ExecutionStopped)
            ));
            assert!(!executed.get());
            assert!(pending.is_none());
            assert_eq!(context.work_counters(key).unwrap(), before);
        });
    }
}

#[test]
fn host_completion_failure_cleans_the_suffix_and_preserves_completed_work() {
    with_operation(|operation, key, _polls, _keys| {
        let mut context = bind_invocation_context(
            operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
            None,
        );
        let parts = &mut context.parts;
        let exclusive = &mut parts.work;
        let storage = &mut parts.ordinary.storage;
        let failure = parts.ordinary.failure;
        let execution_state = parts.ordinary.execution_state;
        let frame = exclusive.work.admit_observed([key], [4]).unwrap();
        // The joint policy installs the tighter limit before reporting the pending-work violation.
        assert!(
            exclusive
                .tighten_policy(storage, key, DimensionPolicy::counter(8, 2))
                .is_err()
        );
        let mut host = ActionHost {
            work: &mut exclusive.work,

            frame,
            failure,
            execution_state,
            boundary: None,
        };
        assert!(matches!(
            host.complete([1]),
            Err(LedgerCause::LimitExceeded {
                class: crate::CounterClass::Consumed,
                value: 4,
                limit: 2,
                ..
            })
        ));
        assert!(!host.frame.active);
        assert_eq!(host.frame.remaining, [3]);
        drop(host);
        assert_eq!(exclusive.counters(key).unwrap(), (4, 1, 0));
        exclusive.check_quiescent().unwrap();
        assert_eq!(failure.get(), Some(PreparationFailureCode::ledger()));
    });
}

#[test]
fn unapplied_completion_failure_has_no_invented_consumption_and_no_later_abandonment() {
    with_operation(|operation, key, _polls, _keys| {
        let mut context = bind_invocation_context(
            operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
            None,
        );
        let parts = &mut context.parts;
        let exclusive = &mut parts.work;
        let failure = parts.ordinary.failure;
        let execution_state = parts.ordinary.execution_state;
        let frame = exclusive.work.admit_observed([key], [1]).unwrap();
        let mut host = ActionHost {
            work: &mut exclusive.work,

            frame,
            failure,
            execution_state,
            boundary: None,
        };
        assert!(matches!(
            host.complete([2]),
            Err(LedgerCause::InactiveLinearWorkPermit)
        ));
        assert!(!host.frame.active);
        drop(host);
        assert_eq!(exclusive.counters(key).unwrap(), (1, 0, 0));
        exclusive.check_quiescent().unwrap();
        assert_eq!(failure.get(), Some(PreparationFailureCode::ledger()));
    });
}

#[test]
fn real_import_boundary_defers_only_unclassified_unwind_and_caught_return_is_sticky() {
    with_operation(|operation, key, _polls, _keys| {
        let mut context = bind_invocation_context(
            operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
            None,
        );
        let parts = &mut context.parts;
        let exclusive = &mut parts.work;
        let failure = parts.ordinary.failure;
        let execution_state = parts.ordinary.execution_state;
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let first = exclusive.work.admit_observed([key], [1]).unwrap();
        let mut host = ActionHost {
            work: &mut exclusive.work,

            frame: first,
            failure,
            execution_state,
            boundary: Some(&boundary),
        };
        host.complete([1]).unwrap();
        host.finish().unwrap();
        let frame = exclusive.work.admit_observed([key], [1]).unwrap();
        let unwind = catch_unwind(AssertUnwindSafe(|| {
            let _host = ActionHost {
                work: &mut exclusive.work,

                frame,
                failure,
                execution_state,
                boundary: Some(&boundary),
            };
            panic!("actual numeric leaf");
        }));
        assert!(unwind.is_err());
        assert_eq!(exclusive.counters(key).unwrap(), (2, 1, 0));
        exclusive.check_quiescent().unwrap();
        assert_eq!(execution_state.get(), StoreExecutionState::UnwindPending);
        assert_eq!(
            failure.get(),
            None,
            "a real importer catch has not classified this unwind"
        );
        StoreExecutionState::settle_caught_unwind(execution_state, failure);
        assert_eq!(
            failure.get(),
            Some(PreparationFailureCode::product_graph(ABANDONED))
        );
        record(failure, PreparationFailureCode::domain(41));
        assert_eq!(
            failure.get(),
            Some(PreparationFailureCode::product_graph(ABANDONED))
        );
    });
}

#[test]
fn cleanup_fault_precedes_later_import_disposition_and_preserves_the_actual_prefix() {
    with_operation(|operation, key, _polls, _keys| {
        let mut context = bind_invocation_context(
            operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
            None,
        );
        let parts = &mut context.parts;
        let exclusive = &mut parts.work;
        let failure = parts.ordinary.failure;
        let execution_state = parts.ordinary.execution_state;
        failure.set(Some(PreparationFailureCode::ledger()));
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let frame = exclusive.work.admit_observed([key], [2]).unwrap();
        let mut host = ActionHost {
            work: &mut exclusive.work,

            frame,
            failure,
            execution_state,
            boundary: Some(&boundary),
        };
        host.complete([1]).unwrap();
        drop(host);
        assert_eq!(exclusive.counters(key).unwrap(), (2, 1, 0));
        exclusive.check_quiescent().unwrap();
        boundary.finish_panicked();
        assert_eq!(failure.get(), Some(PreparationFailureCode::ledger()));
    });
}

#[test]
fn fallible_chunks_and_normally_returned_io_errors_keep_distinct_real_completion_policies() {
    with_operation(|operation, key, _polls, _storage| {
        let cause = Rc::new(17_u8);
        let mut calls = 0;
        operation
            .with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
                let positions = [key];
                let failure = context
                    .run_fallible_action(positions, [1], 1, || {
                        calls += 1;
                        Err::<(), _>(Rc::clone(&cause))
                    })?
                    .unwrap_err();
                assert!(Rc::ptr_eq(&failure, &cause));
                assert_eq!(context.work_counters(key)?, (1, 0, 0));
                assert_eq!(context.parts.ordinary.failure.get(), None);
                let returned_io_error = context
                    .run_action(positions, [1], 1, || {
                        calls += 1;
                        Err::<(), _>(Rc::clone(&cause))
                    })?
                    .unwrap_err();
                assert!(Rc::ptr_eq(&returned_io_error, &cause));
                assert_eq!(context.work_counters(key)?, (2, 1, 0));
                let value = context
                    .run_fallible_action(positions, [1], 1, || {
                        calls += 1;
                        Ok::<_, Rc<u8>>(29_u8)
                    })?
                    .unwrap();
                assert_eq!(value, 29);
                assert_eq!(context.work_counters(key)?, (3, 2, 0));
                context.parts.work.check_quiescent().unwrap();
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, 3);
    });
}

#[test]
fn a_fallible_chunk_panic_reaches_the_actual_caller_catch_and_blocks_reuse() {
    with_operation(|operation, key, _polls, _storage| {
        let mut calls = 0;
        let mut following = false;
        let result = operation.with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(
            |context| {
                let positions = [key];
                context
                    .run_fallible_action(positions, [1], 1, || Ok::<_, ()>(()))?
                    .unwrap();
                let panic = catch_unwind(AssertUnwindSafe(|| {
                    context.run_fallible_action(positions, [1], 1, || -> Result<(), ()> {
                        calls += 1;
                        panic!("the actual detector callback panicked");
                    })
                }));
                assert!(panic.is_err());
                assert_eq!(context.work_counters(key)?, (2, 1, 0));
                context.parts.work.check_quiescent().unwrap();
                assert_eq!(
                    context.parts.ordinary.failure.get(),
                    Some(PreparationFailureCode::product_graph(ABANDONED))
                );
                let result = context.run_fallible_action(positions, [1], 1, || {
                    following = true;
                    Ok::<_, ()>(())
                });
                assert!(result.is_err());
                assert_eq!(context.work_counters(key)?, (2, 1, 0));
                result.map(|_| ())
            },
        );
        assert!(result.is_err());
        assert_eq!(calls, 1);
        assert!(!following);
    });
}

#[test]
fn observed_root_calls_preserve_their_explicit_poll_policy_and_bound_numeric_prefixes() {
    with_operation(|operation, key, polls, _storage| {
        let mut calls = 0;
        operation
            .with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
                let positions = [key];
                context.run_action(positions, [1], 7, || ())?;
                let debt = context.parts.ordinary.debt.get();
                let before = polls.load(Ordering::SeqCst);
                assert_eq!(debt, 7);
                let value = context.run_observed_action(positions, [1], || {
                    calls += 1;
                    Err::<(), _>("returned-io-error")
                })?;
                assert_eq!(value, Err("returned-io-error"));
                let value = context.run_observed_fallible_action(positions, [1], || {
                    calls += 1;
                    Err::<(), _>("detector-error")
                })?;
                assert_eq!(value, Err("detector-error"));
                assert_eq!(context.parts.ordinary.debt.get(), debt);
                assert_eq!(polls.load(Ordering::SeqCst), before);
                context.charge_attempted(positions, [2])?;
                context.complete_observed(positions, [1])?;
                context.complete_direct(positions, [1])?;
                context.charge_observed(positions, [1])?;
                let snapshot = context.dimension_state(key)?;
                assert_eq!((snapshot.attempted(), snapshot.consumed()), (6, 5));
                assert_eq!(context.work_counters(key)?, (6, 5, 0));
                context.parts.work.check_quiescent().unwrap();
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, 2);
    });
}

#[test]
fn ordinary_root_loans_preserve_entry_and_explicit_control_frontiers() {
    with_operation(|operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        operation
            .with_root_execution::<_, StoreInvocationError<TestDimension>>(&boundary, |context| {
                let positions = [key];
                context.run_action(positions, [1], 7, || ())?;
                assert_eq!(context.parts.ordinary.debt.get(), 7);
                assert_eq!(polls.load(Ordering::SeqCst), 1);
                Ok(())
            })
            .unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        operation
            .with_root_execution::<_, StoreInvocationError<TestDimension>>(&boundary, |context| {
                assert_eq!(context.parts.ordinary.debt.get(), 0);
                context.checkpoint()?;
                assert_eq!(context.parts.ordinary.debt.get(), 0);
                assert_eq!(context.work_counters(key)?, (1, 1, 0));
                Ok(())
            })
            .unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 3);
        operation
            .with_service_execution::<_, StoreInvocationError<TestDimension>>(
                &boundary,
                |_context| Ok(()),
            )
            .unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 3);
    });
}

#[test]
fn ordinary_root_denial_returns_the_original_ledger_error_without_an_exit_poll() {
    with_operation(|operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        let denied = operation.with_root_execution::<_, StoreInvocationError<TestDimension>>(
            &boundary,
            |context| {
                let positions = [key];
                context.charge_attempted(positions, [513])
            },
        );
        assert!(matches!(
            denied,
            Err(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    dimension,
                    value: 513,
                    limit: 512,
                    ..
                }
            )) if dimension == TestDimension::Work
        ));
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        let mut following = false;
        assert!(
            operation
                .with_root_execution::<_, StoreInvocationError<TestDimension>>(
                    &boundary,
                    |_context| {
                        following = true;
                        Ok(())
                    }
                )
                .is_err()
        );
        assert!(!following);
        assert_eq!(polls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn ordinary_root_preserves_a_caught_extension_result_until_the_next_real_frontier() {
    with_operation(|operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        let result = operation
            .with_root_execution::<_, StoreInvocationError<TestDimension>>(&boundary, |context| {
                let positions = [key];
                let panic = catch_unwind(AssertUnwindSafe(|| {
                    context.run_observed_fallible_action(positions, [2], || -> Result<(), ()> {
                        panic!("actual detector callback panic")
                    })
                }));
                assert!(panic.is_err());
                assert_eq!(context.work_counters(key)?, (2, 0, 0));
                context.parts.work.check_quiescent().unwrap();
                Ok("extension-fault")
            })
            .unwrap();
        assert_eq!(result, "extension-fault");
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        let mut following = false;
        assert!(
            operation
                .with_root_execution::<_, StoreInvocationError<TestDimension>>(&boundary, |_| {
                    following = true;
                    Ok(())
                })
                .is_err()
        );
        assert!(!following);
        assert_eq!(polls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn importer_return_settles_the_original_caught_unwind_without_polling() {
    let polls = Arc::new(AtomicUsize::new(0));
    let (mut operation, keys) = direct_operation(
        OperationControl::default()
            .with_cancellation(HostPolls(Arc::clone(&polls), CancellationToken::new())),
        512,
    );
    let boundary = StoreImporterBoundary::default();
    assert!(boundary.begin());
    operation.check_execution_running().unwrap();
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        operation.with_root_execution::<_, StoreInvocationError<TestDimension>>(
            &boundary,
            |context| -> Result<(), StoreInvocationError<TestDimension>> {
                let positions = [keys.work_dimension];
                context.run_observed_action(positions, [1], || {
                    panic!("the importer catches the original numeric leaf unwind")
                })
            },
        )
    }));
    assert!(panic.is_err());
    boundary.finish_returned(false);
    let before = polls.load(Ordering::SeqCst);
    operation.settle_importer_return();
    assert!(matches!(
        operation.check_execution_running(),
        Err(StoreRuntimeError::ExecutionStopped)
    ));
    assert_eq!(polls.load(Ordering::SeqCst), before);
    let finished = operation
        .finish_without_output(Some(41), test_final_progress())
        .unwrap();
    assert!(
        matches!(finished.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::ProductGraph && cause.code() == ABANDONED)
    );
    let work = finished
        .snapshot
        .as_ref()
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (1, 0));
    drop(finished);
}

#[test]
fn borrowed_storage_observations_follow_resize_and_actual_token_release() {
    with_operation(|operation, _key, _polls, keys| {
        let storage_key = keys.dimension;
        operation
            .with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
                let observation = context.storage_observation(storage_key)?;
                let baseline = observation.live_bytes(context);
                let mut reservation = context.ordinary_storage().reserve(storage_key, 8)?;
                assert_eq!(observation.live_bytes(context), baseline + 8);
                {
                    let services = context.services();
                    services.validate_live_owner(&reservation)?;
                    services.resize(&mut reservation, 4)?;
                }
                assert_eq!(reservation.raw.bytes(), 4);
                assert_eq!(observation.live_bytes(context), baseline + 4);
                reservation.release_storage([0_u8; 4]);
                assert_eq!(observation.live_bytes(context), baseline);
                Ok(())
            })
            .unwrap();
    });
}

#[test]
fn retained_storage_cannot_grow_above_its_current_admitted_shape() {
    for shrink_first in [false, true] {
        with_operation(|operation, key, _polls, keys| {
            let result = operation
                .with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
                    let observation = context.storage_observation(keys.dimension)?;
                    let baseline = observation.live_bytes(context);
                    let mut reservation = context.services().reserve_retained(keys.dimension, 8)?;
                    assert_eq!(observation.live_bytes(context), baseline + 8);
                    let admitted = if shrink_first {
                        context.services().resize(&mut reservation, 4)?;
                        4
                    } else {
                        8
                    };
                    let growth = if shrink_first { 8 } else { 9 };
                    let rejected = context.services().resize(&mut reservation, growth);
                    assert_eq!(
                        rejected,
                        Err(StoreRuntimeError::ConstructionInvariantUnverified)
                    );
                    assert_eq!(reservation.raw.bytes(), admitted);
                    assert_eq!(observation.live_bytes(context), baseline + admitted);
                    assert_eq!(context.work_counters(key)?, (0, 0, 0));
                    reservation.release_storage(());
                    assert_eq!(observation.live_bytes(context), baseline);
                    rejected
                });
            assert_eq!(
                result,
                Err(StoreRuntimeError::ConstructionInvariantUnverified)
            );
        });
    }
}

#[test]
fn invalid_service_storage_position_fails_before_side_effects() {
    with_operation(|operation, key, polls, keys| {
        let invalid = keys.missing_dimension;
        let expected =
            StoreRuntimeError::Ledger(LedgerCause::UnknownPosition { position: invalid });
        let result = operation.with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(
            |context| {
                let observation = context.storage_observation(keys.dimension)?;
                let before_live = observation.live_bytes(context);
                let before_work = context.work_counters(key)?;
                let before_debt = context.parts.ordinary.debt.get();
                let before_polls = polls.load(Ordering::SeqCst);
                let result = context.services().reserve_retained(invalid, 8);
                assert_eq!(result.as_ref().err(), Some(&expected));
                assert_eq!(observation.live_bytes(context), before_live);
                assert_eq!(context.work_counters(key)?, before_work);
                assert_eq!(context.parts.ordinary.debt.get(), before_debt);
                assert_eq!(polls.load(Ordering::SeqCst), before_polls);
                result.map(|reservation| reservation.release_storage(()))
            },
        );
        assert_eq!(result, Err(expected));
    });
}

#[test]
fn invalid_work_position_never_runs_the_action_callback() {
    with_operation(|operation, key, polls, keys| {
        let dimension = keys.missing_dimension;
        let before = operation.raw.as_ref().unwrap().dimension(keys.dimension);
        let mut called = false;
        let result = operation.with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(
            |context| {
                let positions = [dimension];
                context.run_action(positions, [1], 1, || called = true)
            },
        );
        assert_eq!(
            result,
            Err(StoreRuntimeError::Ledger(LedgerCause::UnknownPosition {
                position: dimension
            }))
        );
        assert!(!called);
        assert_eq!(
            operation.raw.as_ref().unwrap().dimension(keys.dimension),
            before
        );
        let work = operation.raw.as_ref().unwrap().dimension(key).unwrap();
        assert_eq!((work.attempted(), work.consumed()), (0, 0));
        assert_eq!(polls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn live_owner_rejection_preserves_the_original_storage_and_ledger() {
    let (mut source, keys) = direct_operation(OperationControl::default(), 8);
    let reservation = source
        .reserve_initial_storage(keys.retained_dimension, 8)
        .unwrap();
    let payload = vec![7_u8; 8];
    let before_source = source
        .raw
        .as_ref()
        .unwrap()
        .dimension(keys.retained_dimension);
    with_operation(|target, _key, _polls, _keys| {
        let before_target = target
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension);
        let result =
            target.with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
                context.services().validate_live_owner(&reservation)
            });
        assert_eq!(
            result,
            Err(StoreRuntimeError::Ledger(LedgerCause::OwnerMismatch))
        );
        assert_eq!(
            target
                .raw
                .as_ref()
                .unwrap()
                .dimension(keys.retained_dimension),
            before_target
        );
    });
    assert_eq!(
        source
            .raw
            .as_ref()
            .unwrap()
            .dimension(keys.retained_dimension),
        before_source
    );
    source
        .with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
            context.services().validate_live_owner(&reservation)
        })
        .unwrap();
    reservation.release_storage(payload);
    let finished = source
        .finish_without_output(None, test_final_progress())
        .unwrap();
    assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
    drop(finished);
}

#[test]
fn service_regions_poll_only_at_actual_service_frontiers() {
    let token = CancellationToken::new();
    with_cancellable_operation(token.clone(), |operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        token.cancel();
        let value = operation
            .with_service_execution::<_, StoreInvocationError<TestDimension>>(
                &boundary,
                |context| {
                    assert_eq!(context.work_counters(key)?, (0, 0, 0));
                    Ok(17)
                },
            )
            .unwrap();
        assert_eq!(value, 17);
        assert_eq!(polls.load(Ordering::SeqCst), 0);
        let denied = operation.with_service_execution::<_, StoreInvocationError<TestDimension>>(
            &boundary,
            |context| context.services().checkpoint(),
        );
        assert!(matches!(denied, Err(StoreRuntimeError::Control(_))));
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        let mut entered = false;
        assert!(
            operation
                .with_service_execution::<_, StoreInvocationError<TestDimension>>(&boundary, |_| {
                    entered = true;
                    Ok(())
                })
                .is_err()
        );
        assert!(!entered);
        assert_eq!(polls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn direct_service_admission_retains_attempts_and_latches_limit_failure() {
    with_operation(|operation, key, polls, _storage| {
        operation.admit_service_work([key, key], [2, 3]).unwrap();
        let context = bind_invocation_context(
            operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
            None,
        );
        assert_eq!(context.work_counters(key).unwrap(), (5, 0, 0));
        assert!(matches!(
            operation.admit_service_work([key], [508]),
            Err(StoreRuntimeError::Ledger(crate::LedgerCause::LimitExceeded {
                class: crate::CounterClass::Attempted,
                dimension,
                value: 513,
                limit: 512,
            })) if dimension == TestDimension::Work
        ));
        let after_failure = polls.load(Ordering::SeqCst);
        assert!(matches!(
            operation.admit_service_work([], []),
            Err(StoreRuntimeError::ExecutionStopped)
        ));
        assert_eq!(polls.load(Ordering::SeqCst), after_failure);
    });
}

#[test]
fn direct_service_admission_checks_control_before_work() {
    let token = CancellationToken::new();
    with_cancellable_operation(token.clone(), |operation, key, polls, _storage| {
        token.cancel();
        assert!(matches!(
            operation.admit_service_work([key], [513]),
            Err(StoreRuntimeError::Control(
                crate::ControlCause::Cancelled { .. }
            ))
        ));
        assert_eq!(polls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn service_return_does_not_classify_unwind_owned_by_the_registry() {
    with_operation(|operation, key, _polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let context = bind_invocation_context(
            operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
            Some(&boundary),
        );
        let state = context.parts.ordinary.execution_state;
        let failure = context.parts.ordinary.failure;
        let result = execute_invocation_region(context, RegionPolicy::Service, |context| {
            let positions = [key];
            let panic = catch_unwind(AssertUnwindSafe(|| {
                context.run_observed_action(positions, [1], || {
                    panic!("the registry owns classification of this extension unwind")
                })
            }));
            assert!(panic.is_err());
            assert_eq!(state.get(), StoreExecutionState::UnwindPending);
            assert_eq!(failure.get(), None);
            Ok::<_, StoreInvocationError<TestDimension>>(())
        });
        assert!(matches!(result, Err(StoreRuntimeError::ExecutionStopped)));
        assert_eq!(state.get(), StoreExecutionState::UnwindPending);
        assert_eq!(failure.get(), None);
        boundary.finish_panicked();
    });
}

#[test]
fn service_semantic_error_keeps_its_owner_and_stops_later_borrows_without_polling() {
    #[derive(Debug)]
    enum Error {
        Runtime(StoreInvocationError<TestDimension>),
        Semantic(std::rc::Rc<()>),
    }
    impl From<StoreInvocationError<TestDimension>> for Error {
        fn from(cause: StoreInvocationError<TestDimension>) -> Self {
            Self::Runtime(cause)
        }
    }
    with_operation(|operation, _key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let identity = std::rc::Rc::new(());
        let result = operation.with_service_execution::<(), Error>(&boundary, |_| {
            Err(Error::Semantic(std::rc::Rc::clone(&identity)))
        });
        match result {
            Err(Error::Semantic(returned)) => assert!(std::rc::Rc::ptr_eq(&returned, &identity)),
            Err(Error::Runtime(cause)) => {
                panic!("service cleanup replaced the semantic owner: {cause}")
            }
            Ok(()) => panic!("the service returned an error"),
        }
        let mut entered = false;
        let denied = operation.with_service_execution::<_, StoreInvocationError<TestDimension>>(
            &boundary,
            |_| {
                entered = true;
                Ok(())
            },
        );
        assert!(matches!(denied, Err(StoreRuntimeError::ExecutionStopped)));
        assert!(!entered);
        assert_eq!(polls.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn service_region_guard_records_unwind_before_any_action_without_classifying_it() {
    with_operation(|operation, _key, _polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let context = bind_invocation_context(
            operation.raw.as_mut().unwrap().exclusive_parts().unwrap(),
            Some(&boundary),
        );
        let state = context.parts.ordinary.execution_state;
        let failure = context.parts.ordinary.failure;
        let panic = catch_unwind(AssertUnwindSafe(|| {
            execute_invocation_region(
                context,
                RegionPolicy::Service,
                |_| -> Result<(), StoreInvocationError<TestDimension>> {
                    panic!("the service body unwinds before admitting work")
                },
            )
        }));
        assert!(panic.is_err());
        assert_eq!(state.get(), StoreExecutionState::UnwindPending);
        assert_eq!(failure.get(), None);
        boundary.finish_panicked();
    });
}

#[test]
fn progress_borrows_storage_without_resolving_the_actual_pending_work_frame() {
    with_operation(|operation, key, _polls, _keys| {
        operation
            .with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
                let mut frame = context
                    .parts
                    .work
                    .work
                    .admit_observed([key], [2])
                    .map_err(StoreRuntimeError::Ledger)?;
                frame
                    .complete_batch_with_outcome(&mut context.parts.work.work, [1])
                    .into_result()
                    .map_err(StoreRuntimeError::Ledger)?;
                context.report_progress(
                    crate::concrete_store::tests::TestProgress::Build,
                    crate::concrete_store::tests::TestUnit::Items,
                    1,
                    Some(2),
                )?;
                assert_eq!(context.work_counters(key)?, (2, 1, 1));
                assert_eq!(frame.remaining, [1]);
                frame
                    .complete_batch_with_outcome(&mut context.parts.work.work, [1])
                    .into_result()
                    .map_err(StoreRuntimeError::Ledger)?;
                frame
                    .resolve(&mut context.parts.work.work, false)
                    .map_err(StoreRuntimeError::Ledger)?;
                context
                    .parts
                    .work
                    .check_quiescent()
                    .map_err(StoreRuntimeError::Ledger)?;
                Ok(())
            })
            .unwrap();
    });
}
