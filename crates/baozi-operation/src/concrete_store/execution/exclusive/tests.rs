//! Private host-boundary probes use an actual Ledger, not a shadow numeric implementation.
use super::*;
use crate::ledger::{Ledger, LedgerLimits};
use crate::{
    CancellationSignal, CancellationToken, OperationControl, PhysicalStorageAccountFactory,
    PhysicalStorageAccountLimits,
};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Owner;
impl OperationOwner for Owner {}

fn actual_ledger() -> (Ledger<Owner, u8, StoreDimensionKey>, StoreDimensionKey) {
    let catalog = StoreSemanticCatalogId::new(*b"baozi-test-store", NonZeroU32::new(1).unwrap());
    let domain = StoreKeyDomain::try_new(catalog).unwrap();
    let key = domain
        .try_admit_dimension(StoreDimensionSemanticId::new(
            catalog,
            NonZeroU64::new(1).unwrap(),
        ))
        .unwrap();
    let limits = LedgerLimits::new(u64::MAX, [(key, DimensionPolicy::counter(8, 8, 0))]).unwrap();
    (Ledger::try_new(limits, &[1]).unwrap(), key)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct HostProgress;

impl ProgressPhase for HostProgress {
    fn order(self) -> u32 {
        0
    }

    fn stable_id(self) -> &'static str {
        "host"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct HostUnit;

impl ProgressUnit for HostUnit {
    fn stable_id(self) -> &'static str {
        "comparisons"
    }
}

struct HostPolls(Arc<AtomicUsize>, CancellationToken);

impl CancellationSignal for HostPolls {
    fn is_cancelled(&self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        self.1.is_cancelled()
    }
}

#[derive(Clone, Copy)]
struct HostStorageKeys {
    phase: StorePhaseKey,
    dimension: StoreDimensionKey,
    missing_phase: StorePhaseKey,
    missing_dimension: StoreDimensionKey,
}

fn with_operation(
    body: impl FnOnce(
        &mut RetainedStoreOperation<'_, Owner, HostProgress, HostUnit>,
        StoreDimensionKey,
        &AtomicUsize,
        HostStorageKeys,
    ),
) {
    with_cancellable_operation(CancellationToken::new(), body);
}

fn with_cancellable_operation(
    cancellation: CancellationToken,
    body: impl FnOnce(
        &mut RetainedStoreOperation<'_, Owner, HostProgress, HostUnit>,
        StoreDimensionKey,
        &AtomicUsize,
        HostStorageKeys,
    ),
) {
    let catalog = StoreSemanticCatalogId::new(*b"service-host-v1_", NonZeroU32::MIN);
    let domain = StoreKeyDomain::try_new(catalog).unwrap();
    let phase = domain
        .try_admit_phase(crate::StorePhaseSemanticId::new(catalog, NonZeroU64::MIN))
        .unwrap();
    let missing_phase = domain
        .try_admit_phase(crate::StorePhaseSemanticId::new(
            catalog,
            NonZeroU64::new(2).unwrap(),
        ))
        .unwrap();
    let [storage_key, work_key, failure_key] = [1, 2, 3].map(|local| {
        domain
            .try_admit_dimension(StoreDimensionSemanticId::new(
                catalog,
                NonZeroU64::new(local).unwrap(),
            ))
            .unwrap()
    });
    let missing_dimension = domain
        .try_admit_dimension(StoreDimensionSemanticId::new(
            catalog,
            NonZeroU64::new(4).unwrap(),
        ))
        .unwrap();
    let failure_work =
        RetainedStoreFailureTerminalWorkPlan::new(failure_key, 1, u64::MAX, u64::MAX).unwrap();
    let storage_policy = DimensionPolicy::reservable_bytes(
        failure_work.ordinary_attempted_work_limit() - 512,
        failure_work.ordinary_consumed_work_limit() - 512,
        u64::MAX,
        u64::MAX,
    )
    .with_published_outcome_evidence_limit(u64::MAX);
    let limits = LedgerLimits::new(
        u64::MAX,
        [
            (storage_key, storage_policy),
            (work_key, DimensionPolicy::counter(512, 512, 0)),
            (failure_key, failure_work.requirement().dimension_policy()),
        ],
    )
    .unwrap();
    let ledger_plan = StoreLedgerPlan::try_new(domain, limits, &[phase]).unwrap();
    let start = RetainedStoreStartPlan::new(
        RetainedStoreWriterPlan::new(
            phase,
            storage_key,
            storage_key,
            RetainedStoreBatchLimits::new(32, 8).unwrap(),
        ),
        RetainedStoreSharePlan::new(storage_key, storage_key),
        StoreFallbackEnvelope::new(91),
        storage_key,
        1,
        storage_key,
        1,
        failure_work,
    );
    let factory =
        PhysicalStorageAccountFactory::try_new_for_live_accounts(NonZeroU64::MIN).unwrap();
    let account = factory
        .try_create_account(PhysicalStorageAccountLimits::new(1 << 20, 32).unwrap())
        .unwrap();
    let polls = Arc::new(AtomicUsize::new(0));
    let control =
        OperationControl::default().with_cancellation(HostPolls(Arc::clone(&polls), cancellation));
    let mut root = StoreInvocationRoot::<Owner, HostProgress, HostUnit>::new();
    let mut operation =
        RetainedStoreOperation::try_start(&mut root, control, ledger_plan, &account, start)
            .unwrap();
    polls.store(0, Ordering::SeqCst);
    body(
        &mut operation,
        work_key,
        &polls,
        HostStorageKeys {
            phase,
            dimension: storage_key,
            missing_phase,
            missing_dimension,
        },
    );
    drop(operation);
    drop(root);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn copy_actions_reject_invalid_cost_before_admitting_work() {
    for max_cost in [0, 257] {
        with_operation(|operation, key, _polls, _storage| {
            let mut context = operation.invocation_context(None).unwrap();
            let layout = context.bind_work([key]).unwrap();
            let mut pending = None;
            context
                .run_copy_unit(layout, &mut pending, 1, || ())
                .unwrap();
            let before = context.work_counters(key).unwrap();
            let executed = Cell::new(false);
            assert!(matches!(
                context.run_copy_unit(layout, &mut pending, max_cost, || executed.set(true)),
                Err(StoreRuntimeError::FallbackOnly)
            ));
            assert!(!executed.get());
            assert!(pending.is_none());
            assert_eq!(context.work_counters(key).unwrap(), before);
        });
    }
}

#[test]
fn host_completion_failure_cleans_the_suffix_before_any_result_is_disposed() {
    let (mut owner, key) = actual_ledger();
    let (mut exclusive, mut storage) = owner.view().into_exclusive().unwrap();
    let layout = exclusive.bind([key]).unwrap();
    let frame = layout
        .admit_observed(&mut exclusive.work, [4], WorkLane::Producer)
        .unwrap();
    // The actual joint policy method installs the tighter limits before returning its current
    // pending-policy violation. This probes the same completion category as the legacy live alias.
    assert!(
        exclusive
            .tighten_policy(&mut storage, key, DimensionPolicy::counter(8, 2, 0))
            .is_err()
    );
    let physical = Cell::new(0);
    let failure = Cell::new(None);
    let execution_state = Cell::new(StoreExecutionState::Running);
    let mut host = ActionHost {
        work: &mut exclusive.work,
        layout,
        frame,
        admitted: [4],
        failure: &failure,
        execution_state: &execution_state,
        boundary: None,
    };
    physical.set(1);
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
    assert_eq!(physical.get(), 1);
    assert_eq!(exclusive.counters(key).unwrap(), (4, 1, 0));
    exclusive.check_quiescent().unwrap();
    assert_eq!(failure.get(), Some(PreparationFailureCode::ledger()));
}

#[test]
fn unapplied_completion_failure_has_no_invented_consumption_and_no_later_abandonment() {
    let (mut owner, key) = actual_ledger();
    let (mut exclusive, _storage) = owner.view().into_exclusive().unwrap();
    let layout = exclusive.bind([key]).unwrap();
    let frame = layout
        .admit_observed(&mut exclusive.work, [1], WorkLane::Producer)
        .unwrap();
    let failure = Cell::new(None);
    let execution_state = Cell::new(StoreExecutionState::Running);
    let mut host = ActionHost {
        work: &mut exclusive.work,
        layout,
        frame,
        admitted: [1],
        failure: &failure,
        execution_state: &execution_state,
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
}

#[test]
fn real_import_boundary_defers_only_unclassified_unwind_and_caught_return_is_sticky() {
    let (mut owner, key) = actual_ledger();
    let (mut exclusive, _storage) = owner.view().into_exclusive().unwrap();
    let layout = exclusive.bind([key]).unwrap();
    let failure = Cell::new(None);
    let execution_state = Cell::new(StoreExecutionState::Running);
    let boundary = StoreImporterBoundary::default();
    assert!(boundary.begin());
    let physical = Cell::new(0);
    let first = layout
        .admit_observed(&mut exclusive.work, [1], WorkLane::Producer)
        .unwrap();
    let mut host = ActionHost {
        work: &mut exclusive.work,
        layout,
        frame: first,
        admitted: [1],
        failure: &failure,
        execution_state: &execution_state,
        boundary: Some(&boundary),
    };
    physical.set(1);
    host.complete([1]).unwrap();
    host.finish().unwrap();
    let frame = layout
        .admit_observed(&mut exclusive.work, [1], WorkLane::Producer)
        .unwrap();
    let unwind = catch_unwind(AssertUnwindSafe(|| {
        let _host = ActionHost {
            work: &mut exclusive.work,
            layout,
            frame,
            admitted: [1],
            failure: &failure,
            execution_state: &execution_state,
            boundary: Some(&boundary),
        };
        physical.set(2);
        panic!("actual numeric leaf");
    }));
    assert!(unwind.is_err());
    assert_eq!(physical.get(), 2);
    assert_eq!(exclusive.counters(key).unwrap(), (2, 1, 0));
    exclusive.check_quiescent().unwrap();
    assert_eq!(execution_state.get(), StoreExecutionState::UnwindPending);
    assert_eq!(
        failure.get(),
        None,
        "a real importer catch has not classified this unwind"
    );
    StoreExecutionState::settle_caught_unwind(&execution_state, &failure);
    assert_eq!(
        failure.get(),
        Some(PreparationFailureCode::product_graph(ABANDONED))
    );
    record(&failure, PreparationFailureCode::domain(41));
    assert_eq!(
        failure.get(),
        Some(PreparationFailureCode::product_graph(ABANDONED))
    );
}

#[test]
fn cleanup_fault_precedes_later_import_disposition_and_preserves_the_actual_prefix() {
    let (mut owner, key) = actual_ledger();
    let (mut exclusive, _storage) = owner.view().into_exclusive().unwrap();
    let layout = exclusive.bind([key]).unwrap();
    let failure = Cell::new(Some(PreparationFailureCode::ledger()));
    let state = Cell::new(StoreExecutionState::Running);
    let boundary = StoreImporterBoundary::default();
    assert!(boundary.begin());
    let frame = layout
        .admit_observed(&mut exclusive.work, [2], WorkLane::Producer)
        .unwrap();
    let mut host = ActionHost {
        work: &mut exclusive.work,
        layout,
        frame,
        admitted: [2],
        failure: &failure,
        execution_state: &state,
        boundary: Some(&boundary),
    };
    host.complete([1]).unwrap();
    drop(host);
    assert_eq!(exclusive.counters(key).unwrap(), (2, 1, 0));
    exclusive.check_quiescent().unwrap();
    boundary.finish_panicked();
    assert_eq!(failure.get(), Some(PreparationFailureCode::ledger()));
}

#[test]
fn fallible_chunks_and_normally_returned_io_errors_keep_distinct_real_completion_policies() {
    with_operation(|operation, key, _polls, _storage| {
        let cause = Rc::new(17_u8);
        let mut calls = 0;
        operation
            .with_exclusive_execution::<_, StoreInvocationError>(|context| {
                let layout = context.bind_group([key])?;
                let failure = context
                    .run_fallible_action(layout, [1], 1, || {
                        calls += 1;
                        Err::<(), _>(Rc::clone(&cause))
                    })?
                    .unwrap_err();
                assert!(Rc::ptr_eq(&failure, &cause));
                assert_eq!(context.work_counters(key)?, (1, 0, 0));
                assert_eq!(context.parts.ordinary.failure.get(), None);
                let returned_io_error = context
                    .run_action(layout, [1], 1, || {
                        calls += 1;
                        Err::<(), _>(Rc::clone(&cause))
                    })?
                    .unwrap_err();
                assert!(Rc::ptr_eq(&returned_io_error, &cause));
                assert_eq!(context.work_counters(key)?, (2, 1, 0));
                let value = context
                    .run_fallible_action(layout, [1], 1, || {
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
        let result = operation.with_exclusive_execution::<_, StoreInvocationError>(|context| {
            let layout = context.bind_group([key])?;
            context
                .run_fallible_action(layout, [1], 1, || Ok::<_, ()>(()))?
                .unwrap();
            let panic = catch_unwind(AssertUnwindSafe(|| {
                context.run_fallible_action(layout, [1], 1, || -> Result<(), ()> {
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
            let result = context.run_fallible_action(layout, [1], 1, || {
                following = true;
                Ok::<_, ()>(())
            });
            assert!(result.is_err());
            assert_eq!(context.work_counters(key)?, (2, 1, 0));
            result.map(|_| ())
        });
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
            .with_exclusive_execution::<_, StoreInvocationError>(|context| {
                let layout = context.bind_group([key])?;
                context.run_action(layout, [1], 7, || ())?;
                let debt = context.parts.ordinary.debt.get();
                let before = polls.load(Ordering::SeqCst);
                assert_eq!(debt, 7);
                let value = context.run_observed_action(layout, [1], || {
                    calls += 1;
                    Err::<(), _>("returned-io-error")
                })?;
                assert_eq!(value, Err("returned-io-error"));
                let value = context.run_observed_fallible_action(layout, [1], || {
                    calls += 1;
                    Err::<(), _>("detector-error")
                })?;
                assert_eq!(value, Err("detector-error"));
                assert_eq!(context.parts.ordinary.debt.get(), debt);
                assert_eq!(polls.load(Ordering::SeqCst), before);
                context.charge_attempted_bound(layout, [2])?;
                context.complete_observed_bound(layout, [1])?;
                context.complete_direct_bound(layout, [1])?;
                context.charge_observed_bound(layout, [1])?;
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
            .with_root_execution::<_, StoreInvocationError>(&boundary, |context| {
                let layout = context.bind_group([key])?;
                context.run_action(layout, [1], 7, || ())?;
                assert_eq!(context.parts.ordinary.debt.get(), 7);
                assert_eq!(polls.load(Ordering::SeqCst), 1);
                Ok(())
            })
            .unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        operation
            .with_root_execution::<_, StoreInvocationError>(&boundary, |context| {
                assert_eq!(context.parts.ordinary.debt.get(), 0);
                context.checkpoint()?;
                assert_eq!(context.parts.ordinary.debt.get(), 0);
                assert_eq!(context.work_counters(key)?, (1, 1, 0));
                Ok(())
            })
            .unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 3);
        operation
            .with_service_execution::<_, StoreInvocationError>(&boundary, |_context| Ok(()))
            .unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 3);
    });
}

#[test]
fn ordinary_root_denial_returns_the_original_ledger_error_without_an_exit_poll() {
    with_operation(|operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        let denied =
            operation.with_root_execution::<_, StoreInvocationError>(&boundary, |context| {
                let layout = context.bind_group([key])?;
                context.charge_attempted_bound(layout, [513])
            });
        assert!(matches!(
            denied,
            Err(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    dimension,
                    value: 513,
                    limit: 512,
                    ..
                }
            )) if dimension == key
        ));
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        let mut following = false;
        assert!(
            operation
                .with_root_execution::<_, StoreInvocationError>(&boundary, |_context| {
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
fn ordinary_root_preserves_a_caught_extension_result_until_the_next_real_frontier() {
    with_operation(|operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        let result = operation
            .with_root_execution::<_, StoreInvocationError>(&boundary, |context| {
                let layout = context.bind_group([key])?;
                let panic = catch_unwind(AssertUnwindSafe(|| {
                    context.run_observed_fallible_action(layout, [2], || -> Result<(), ()> {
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
                .with_root_execution::<_, StoreInvocationError>(&boundary, |_| {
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
    with_operation(|operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        operation.check_execution_running().unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 0);
        let panic = catch_unwind(AssertUnwindSafe(|| {
            operation.with_root_execution::<_, StoreInvocationError>(
                &boundary,
                |context| -> Result<(), StoreInvocationError> {
                    let layout = context.bind_group([key])?;
                    context.run_observed_action(layout, [1], || {
                        panic!("the importer catches the original numeric leaf unwind")
                    })
                },
            )
        }));
        assert!(panic.is_err());
        assert!(operation.raw.loan().sticky_terminal_cause().is_none());
        boundary.finish_returned(false);
        let before = polls.load(Ordering::SeqCst);
        operation.settle_importer_return();
        assert_eq!(
            operation.raw.loan().sticky_terminal_cause(),
            Some(PreparationFailureCode::product_graph(ABANDONED))
        );
        assert!(matches!(
            operation.check_execution_running(),
            Err(StoreRuntimeError::FallbackOnly)
        ));
        assert_eq!(polls.load(Ordering::SeqCst), before);
    });
}

#[test]
fn borrowed_storage_observations_follow_atomic_transitions_and_actual_token_release() {
    with_operation(|operation, _key, _polls, keys| {
        let phase = keys.phase;
        let storage_key = keys.dimension;
        operation
            .with_exclusive_execution::<_, StoreInvocationError>(|context| {
                let observation = context.storage_observation(storage_key)?;
                let baseline = observation.live_bytes(context);
                let mut reservation = context.ordinary_storage().reserve(phase, storage_key, 8)?;
                assert_eq!(observation.live_bytes(context), baseline + 8);
                {
                    let services = context.services();
                    services.validate_live_owner(&reservation)?;
                    services.transition(&mut reservation, phase, storage_key, 4)?;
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
fn borrowed_storage_transition_keeps_the_original_retained_output_rejection() {
    with_operation(|operation, _key, _polls, keys| {
        let phase = keys.phase;
        let storage_key = keys.dimension;
        let result = operation.with_exclusive_execution::<_, StoreInvocationError>(|context| {
            let observation = context.storage_observation(storage_key)?;
            let baseline = observation.live_bytes(context);
            let mut retained = context
                .services()
                .reserve_retained(phase, storage_key, 8, 1)?;
            let before = observation.live_bytes(context);
            let result = context
                .services()
                .transition(&mut retained, phase, storage_key, 4);
            assert!(matches!(
                &result,
                Err(StoreRuntimeError::Ledger(LedgerCause::OwnerMismatch))
            ));
            assert_eq!(retained.raw.bytes(), 8);
            assert_eq!(retained.physical.as_ref().unwrap().admitted_bytes(), 8);
            assert_eq!(observation.live_bytes(context), before);
            retained.release_storage([0_u8; 8]);
            assert_eq!(observation.live_bytes(context), baseline);
            result
        });
        assert!(matches!(
            result,
            Err(StoreRuntimeError::Ledger(LedgerCause::OwnerMismatch))
        ));
    });
}

#[test]
fn missing_and_foreign_service_storage_labels_fail_before_side_effects() {
    let catalog = StoreSemanticCatalogId::new(*b"service-host-v1_", NonZeroU32::MIN);
    let foreign_domain = StoreKeyDomain::try_new(catalog).unwrap();
    let foreign_phase = foreign_domain
        .try_admit_phase(crate::StorePhaseSemanticId::new(catalog, NonZeroU64::MIN))
        .unwrap();
    let foreign_dimension = foreign_domain
        .try_admit_dimension(StoreDimensionSemanticId::new(catalog, NonZeroU64::MIN))
        .unwrap();
    for (reject_phase, foreign) in [(false, false), (true, false), (false, true), (true, true)] {
        with_operation(|operation, key, polls, keys| {
            let rejected_phase = if foreign {
                foreign_phase
            } else {
                keys.missing_phase
            };
            let rejected_dimension = if foreign {
                foreign_dimension
            } else {
                keys.missing_dimension
            };
            let expected = StoreRuntimeError::Ledger(if reject_phase {
                LedgerCause::UnknownPhase
            } else {
                LedgerCause::UnknownDimension {
                    dimension: rejected_dimension,
                }
            });
            let result = operation.with_exclusive_execution::<_, StoreInvocationError>(|context| {
                let observation = context.storage_observation(keys.dimension)?;
                let before_live = observation.live_bytes(context);
                let before_work = context.work_counters(key)?;
                let before_share_work = context.work_counters(keys.dimension)?;
                let before_account = context.parts.account.snapshot();
                let before_debt = context.parts.ordinary.debt.get();
                let before_polls = polls.load(Ordering::SeqCst);
                let result = context.services().reserve_retained(
                    if reject_phase {
                        rejected_phase
                    } else {
                        keys.phase
                    },
                    if reject_phase {
                        keys.dimension
                    } else {
                        rejected_dimension
                    },
                    8,
                    1,
                );
                assert_eq!(result.as_ref().err(), Some(&expected));
                assert_eq!(observation.live_bytes(context), before_live);
                assert_eq!(context.work_counters(key)?, before_work);
                assert_eq!(context.work_counters(keys.dimension)?, before_share_work);
                assert_eq!(context.parts.account.snapshot(), before_account);
                assert_eq!(context.parts.ordinary.debt.get(), before_debt);
                assert_eq!(polls.load(Ordering::SeqCst), before_polls);
                result.map(|reservation| reservation.release_storage(()))
            });
            assert_eq!(result, Err(expected));
        });
    }
}

#[test]
fn service_regions_poll_only_at_actual_service_frontiers() {
    let token = CancellationToken::new();
    with_cancellable_operation(token.clone(), |operation, key, polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        token.cancel();
        let value = operation
            .with_service_execution::<_, StoreInvocationError>(&boundary, |context| {
                assert_eq!(context.work_counters(key)?, (0, 0, 0));
                Ok(17)
            })
            .unwrap();
        assert_eq!(value, 17);
        assert_eq!(polls.load(Ordering::SeqCst), 0);
        let denied = operation
            .with_service_execution::<_, StoreInvocationError>(&boundary, |context| {
                context.services().checkpoint()
            });
        assert!(matches!(denied, Err(StoreRuntimeError::Control(_))));
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        let mut entered = false;
        assert!(
            operation
                .with_service_execution::<_, StoreInvocationError>(&boundary, |_| {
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
        let context = operation.invocation_context(None).unwrap();
        assert_eq!(context.work_counters(key).unwrap(), (5, 0, 0));
        assert!(matches!(
            operation.admit_service_work([key], [508]),
            Err(StoreRuntimeError::Ledger(crate::LedgerCause::LimitExceeded {
                class: crate::CounterClass::Attempted,
                dimension,
                value: 513,
                limit: 512,
            })) if dimension == key
        ));
        let after_failure = polls.load(Ordering::SeqCst);
        assert!(matches!(
            operation.admit_service_work([], []),
            Err(StoreRuntimeError::FallbackOnly)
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
        let context = operation.invocation_context(Some(&boundary)).unwrap();
        let state = context.parts.ordinary.execution_state;
        let failure = context.parts.ordinary.failure;
        let result = execute_invocation_region(context, RegionPolicy::Service, |context| {
            let layout = context.bind_group([key])?;
            let panic = catch_unwind(AssertUnwindSafe(|| {
                context.run_observed_action(layout, [1], || {
                    panic!("the registry owns classification of this extension unwind")
                })
            }));
            assert!(panic.is_err());
            assert_eq!(state.get(), StoreExecutionState::UnwindPending);
            assert_eq!(failure.get(), None);
            Ok::<_, StoreInvocationError>(())
        });
        assert!(matches!(result, Err(StoreRuntimeError::FallbackOnly)));
        assert_eq!(state.get(), StoreExecutionState::UnwindPending);
        assert_eq!(failure.get(), None);
        boundary.finish_panicked();
    });
}

#[test]
fn service_semantic_error_keeps_its_owner_and_stops_later_borrows_without_polling() {
    #[derive(Debug)]
    enum Error {
        Runtime(StoreInvocationError),
        Semantic(std::rc::Rc<()>),
    }
    impl From<StoreInvocationError> for Error {
        fn from(cause: StoreInvocationError) -> Self {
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
        let denied = operation.with_service_execution::<_, StoreInvocationError>(&boundary, |_| {
            entered = true;
            Ok(())
        });
        assert!(matches!(denied, Err(StoreRuntimeError::FallbackOnly)));
        assert!(!entered);
        assert_eq!(polls.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn service_region_guard_records_unwind_before_any_action_without_classifying_it() {
    with_operation(|operation, _key, _polls, _storage| {
        let boundary = StoreImporterBoundary::default();
        assert!(boundary.begin());
        let context = operation.invocation_context(Some(&boundary)).unwrap();
        let state = context.parts.ordinary.execution_state;
        let failure = context.parts.ordinary.failure;
        let panic = catch_unwind(AssertUnwindSafe(|| {
            execute_invocation_region(
                context,
                RegionPolicy::Service,
                |_| -> Result<(), StoreInvocationError> {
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
