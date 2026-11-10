use super::*;
use crate::__retained_store_integration::authority::SharedRetainedStorage;
use crate::concrete_store::tests::{
    TestKeys, TestOwner, TestProgress, TestUnit, test_account, test_factory, test_operation_plan,
};
use crate::{CancellationToken, CapacityPlan};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

type Root = StoreInvocationRoot<TestOwner, TestProgress, TestUnit>;

fn policy(keys: TestKeys) -> StoreOutputPolicy {
    StoreOutputPolicy {
        phase: keys.phase,
        work_dimension: keys.work_dimension,
        scratch_dimension: keys.dimension,
        retained_dimension: keys.dimension,
        output_dimension: keys.dimension,
        evidence_dimension: keys.dimension,
        semantic_bytes_dimension: Some(keys.work_dimension),
    }
}
fn progress() -> FinalProgress<TestProgress, TestUnit> {
    FinalProgress::new(TestProgress::Build, TestUnit::Items, 3)
}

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

fn build<'op>(
    execution: &mut StoreOutputExecution<'op, TestOwner, TestProgress, TestUnit>,
    drops: &Arc<AtomicUsize>,
) -> Result<SharedRetainedStorage<Payload>, StoreRuntimeError> {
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
        .map_err(StoreOutputStorageBuildError::<Infallible>::into_runtime)
}

#[test]
fn direct_typed_success_commits_real_owners_and_one_primary_destination() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let polls = Arc::new(AtomicUsize::new(0));
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let permit = operation
        .try_output_assembly(policy(keys), None)
        .unwrap()
        .issue_finalization(origin, None, progress())
        .unwrap();
    let final_polls = polls.load(Ordering::SeqCst);
    let published = permit.commit().unwrap();
    assert_eq!(polls.load(Ordering::SeqCst), final_polls);
    assert_eq!(storage.as_ref().values, [11, 17, 23]);
    assert!(published.lineage.account().is_same_account(&account));
    assert_eq!(
        published
            .ledger_evidence
            .dimension(keys.dimension)
            .unwrap()
            .committed_canonical_output(),
        1
    );
    assert_eq!(
        published
            .ledger_evidence
            .dimension(keys.work_dimension)
            .unwrap()
            .consumed(),
        3
    );
    assert!(published.outcome_evidence.is_none());
    assert_eq!(
        published
            .ledger_evidence
            .dimension(keys.dimension)
            .unwrap()
            .published_outcome_evidence(),
        1
    );
    drop(published);
    drop(root);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(storage);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn returned_typed_build_error_stops_later_work_without_an_exit_poll() {
    let account = test_account(&test_factory());
    let polls = Arc::new(AtomicUsize::new(0));
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let mut before_return = 0;
    let error = operation
        .with_output_execution::<(), StoreRuntimeError>(policy(keys), None, |execution| {
            execution.run_unit(|| ())?;
            before_return = polls.load(Ordering::SeqCst);
            Err(StoreRuntimeError::SuccessOutcomeRejected)
        })
        .unwrap_err();
    assert_eq!(error, StoreRuntimeError::SuccessOutcomeRejected);
    assert_eq!(polls.load(Ordering::SeqCst), before_return);
    assert!(matches!(
        operation.check_execution_running(),
        Err(StoreRuntimeError::FallbackOnly)
    ));
    let mut entered = false;
    assert!(matches!(
        operation.with_output_execution::<(), StoreRuntimeError>(policy(keys), None, |_| {
            entered = true;
            Ok(())
        }),
        Err(StoreRuntimeError::FallbackOnly)
    ));
    assert!(!entered);
    assert_eq!(polls.load(Ordering::SeqCst), before_return);
    let (fallback, _) = operation
        .prepare_minimal_fallback_with_progress(61, progress())
        .unwrap();
    let published = fallback.handoff();
    let work = published
        .ledger_evidence
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (1, 1));
    assert!(matches!(
        published.ledger_evidence.header().terminal_cause(),
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::Requested && cause.code() == 61
    ));
    drop(published);
    drop(root);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn final_cancellation_keeps_original_failure_and_never_publishes_typed_output() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let token = CancellationToken::new();
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default().with_cancellation(token.clone()),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let output = operation.try_output_assembly(policy(keys), None).unwrap();
    token.cancel();
    let rejected = match output.issue_finalization(origin, None, progress()) {
        Ok(_) => panic!("cancelled typed output"),
        Err(rejected) => rejected,
    };
    assert!(matches!(rejected.cause(), StoreRuntimeError::Control(_)));
    drop(storage);
    let fallback = rejected.reject(97).unwrap().handoff();
    assert_eq!(
        fallback
            .ledger_evidence
            .dimension(keys.dimension)
            .unwrap()
            .committed_canonical_output(),
        0
    );
    assert!(matches!(
        fallback.ledger_evidence.header().terminal_cause(),
        StoreTerminalCause::Failure(_)
    ));
    drop(fallback);
    drop(root);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn generation_rejection_releases_candidate_then_commits_original_fallback() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let permit = operation
        .try_output_assembly(policy(keys), None)
        .unwrap()
        .issue_finalization(origin, None, progress())
        .unwrap();
    drop(storage);
    let fallback = permit.reject(99).unwrap().handoff();
    assert_eq!(fallback.fallback.value().code(), 91);
    assert_eq!(
        fallback
            .ledger_evidence
            .dimension(keys.dimension)
            .unwrap()
            .committed_canonical_output(),
        0
    );
    drop(fallback);
    drop(root);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn shared_typed_owner_survives_source_lineage_and_source_root_drop() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let mut source_root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut source_root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let source = operation
        .try_output_assembly(policy(keys), None)
        .unwrap()
        .issue_finalization(origin, None, progress())
        .unwrap()
        .commit()
        .unwrap();
    let before = account.snapshot().live_retained_allocations();
    let mut target_root = Root::new();
    let (ledger, start, target_keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let target = RetainedStoreOperation::try_start(
        &mut target_root,
        OperationControl::default(),
        ledger,
        source.lineage.account(),
        start,
    )
    .unwrap();
    let mut target = target
        .try_output_assembly(policy(target_keys), None)
        .unwrap();
    let (shared, target_origin) = target
        .with_output_execution::<_, StoreRuntimeError>(
            policy(target_keys),
            Some(&source.lineage),
            |execution| Ok((execution.try_share_storage(&storage)?, execution.origin())),
        )
        .unwrap();
    let published = target
        .issue_finalization(target_origin, None, progress())
        .unwrap()
        .commit()
        .unwrap();
    assert!(!published.lineage.is_same_publication(&source.lineage));
    drop(source);
    drop(source_root);
    drop(storage);
    assert_eq!(shared.as_ref().values, [11, 17, 23]);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    assert!(account.snapshot().live_retained_allocations() <= before + 1);
    drop(published);
    drop(target_root);
    drop(shared);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn conservative_copy_cost_is_not_numeric_work_and_scratch_can_grow() {
    let account = test_account(&test_factory());
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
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
    let state = operation
        .producer_host()
        .dimension_state(keys.work_dimension)
        .unwrap();
    assert_eq!((state.attempted(), state.consumed()), (3, 3));
    let fallback = operation.prepare_minimal_fallback(13).unwrap();
    drop(fallback);
    drop(root);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn validation_start_progress_preserves_observer_cancellation_without_charging_work() {
    let account = test_account(&test_factory());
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
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation =
        RetainedStoreOperation::try_start(&mut root, control, ledger, &account, start).unwrap();
    let mut executed = false;
    let rejected =
        operation.with_output_execution::<(), StoreRuntimeError>(policy(keys), None, |execution| {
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
        .producer_host()
        .dimension_state(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (0, 0));
    drop(operation.prepare_minimal_fallback(29).unwrap());
    drop(root);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn actual_capacity_releases_headroom_before_the_next_physical_admission() {
    let factory = test_factory();
    let baseline = {
        let account = test_account(&factory);
        let mut root = Root::new();
        let (ledger, start, _) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        let operation = RetainedStoreOperation::try_start(
            &mut root,
            OperationControl::default(),
            ledger,
            &account,
            start,
        )
        .unwrap();
        let baseline = account.snapshot();
        drop(operation.prepare_minimal_fallback(17).unwrap());
        drop(root);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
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
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let logical_baseline = operation
        .producer_host()
        .dimension_state(keys.dimension)
        .unwrap()
        .live_bytes();
    let first = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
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
                .map_err(StoreOutputStorageBuildError::<Infallible>::into_runtime)
        })
        .unwrap();
    assert_eq!(
        account.snapshot().live_retained_bytes(),
        baseline.live_retained_bytes() + header + 3
    );
    assert_eq!(
        operation
            .producer_host()
            .dimension_state(keys.dimension)
            .unwrap()
            .live_bytes(),
        logical_baseline + header + 3
    );
    let second = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            let capacity = CapacityPlan::for_type::<u8>(0, 0, 1).unwrap();
            execution
                .try_retain_storage([capacity], 1, 0, |control| {
                    let values = control.run_unit(|| vec![9_u8])?;
                    let bytes = capacity.finish(0, values.capacity()).unwrap();
                    Ok((values, bytes, u64::from(bytes != 0)))
                })
                .map_err(StoreOutputStorageBuildError::<Infallible>::into_runtime)
        })
        .unwrap();
    assert_eq!(account.snapshot().live_retained_bytes(), limit);
    assert_eq!(first.as_ref(), &[1, 2, 3]);
    assert_eq!(second.as_ref(), &[9]);
    drop(first);
    drop(second);
    drop(operation.prepare_minimal_fallback(19).unwrap());
    drop(root);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn invalid_actual_backing_facts_release_the_original_payload_and_admission() {
    for (bytes, allocations) in [(2, 1), (1, 2), (1, u64::MAX), (u64::MAX, 1), (1, 0)] {
        let account = test_account(&test_factory());
        let drops = Arc::new(AtomicUsize::new(0));
        let mut root = Root::new();
        let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        let mut operation = RetainedStoreOperation::try_start(
            &mut root,
            OperationControl::default(),
            ledger,
            &account,
            start,
        )
        .unwrap();
        let before = account.snapshot();
        let rejected = operation.with_output_execution::<_, StoreRuntimeError>(
            policy(keys),
            None,
            |execution| {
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
                    .map_err(StoreOutputStorageBuildError::<Infallible>::into_runtime)
            },
        );
        assert!(matches!(
            rejected,
            Err(StoreRuntimeError::ConstructionInvariantUnverified)
                | Err(StoreRuntimeError::AccountingOverflow)
        ));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            before.live_retained_bytes()
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            before.live_retained_allocations()
        );
        drop(operation.prepare_minimal_fallback(23).unwrap());
        drop(root);
        assert!(!account.snapshot().poisoned());
    }
}

#[test]
fn foreign_same_shape_candidate_origin_is_rejected_before_final_control() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let mut first_root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut first = RetainedStoreOperation::try_start(
        &mut first_root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let (first_storage, origin) = first
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let polls = Arc::new(AtomicUsize::new(0));
    let mut second_root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut second = RetainedStoreOperation::try_start(
        &mut second_root,
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let second_storage = second
        .with_output_execution(policy(keys), None, |execution| build(execution, &drops))
        .unwrap();
    let output = second.try_output_assembly(policy(keys), None).unwrap();
    let preflight_polls = polls.load(Ordering::SeqCst);
    let rejected = match output.issue_finalization(origin, None, progress()) {
        Ok(_) => panic!("same-shape foreign origin was accepted"),
        Err(rejected) => rejected,
    };
    assert!(matches!(
        rejected.cause(),
        StoreRuntimeError::InvalidSourceSlot
    ));
    assert_eq!(polls.load(Ordering::SeqCst), preflight_polls);
    drop(second_storage);
    drop(rejected.reject(73).unwrap());
    drop(second_root);
    drop(first_storage);
    drop(first.prepare_minimal_fallback(71).unwrap());
    drop(first_root);
    assert_eq!(drops.load(Ordering::SeqCst), 2);
    assert!(!account.snapshot().poisoned());
}

#[derive(Clone, Copy)]
struct EvidenceTag;

#[test]
fn typed_publication_retains_real_evidence_and_validates_its_exact_closure() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 2);
    let operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let writer = RetainedStoreWriterPlan::new(
        keys.phase,
        keys.dimension,
        keys.dimension,
        RetainedStoreBatchLimits::new(3, 1).unwrap(),
    );
    let evidence_plan = RetainedStoreBlockTablePlan::new(writer, 2, 2).unwrap();
    let mut output = operation
        .try_output_assembly(policy(keys), Some(evidence_plan))
        .unwrap();
    assert!(matches!(
        output.inner.raw.loan_mut().storage_operation(),
        Err(crate::retained::RetainedPublicationError::WrongOutcomeMode)
    ));
    let relation = output
        .ordinary()
        .try_retain_outcome_evidence_sequence_controlled(
            SequencePlan::<u32>::new(3).unwrap(),
            keys.work_dimension,
            EvidenceTag,
            |writer, control| {
                for value in [2, 0, 1] {
                    control.run_unit(|| writer.push(value))?;
                }
                Ok(())
            },
        )
        .unwrap();
    let evidence_root = output
        .ordinary()
        .try_retain_outcome_evidence_records_controlled(
            RecordPlan::new(1, 1).unwrap(),
            keys.work_dimension,
            EvidenceTag,
            |writer, control| {
                writer.write_row_controlled(|row| {
                    control.run_unit(|| row.write_sequence_ref(relation))
                })
            },
        )
        .unwrap();
    let (storage, origin) = output
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let seal = output
        .validate_evidence(evidence_root, |session, root| {
            session.records(root).is_some()
                && session
                    .sequence(relation)
                    .is_some_and(|values| values.as_slice() == [2, 0, 1])
        })
        .unwrap();
    let published = output
        .issue_finalization(origin, Some(seal), progress())
        .unwrap()
        .commit()
        .unwrap();
    let work = published
        .ledger_evidence
        .dimension(keys.work_dimension)
        .unwrap();
    assert_eq!((work.attempted(), work.consumed()), (7, 7));
    let evidence = published
        .outcome_evidence
        .unwrap()
        .into_store(evidence_root)
        .unwrap();
    drop(published.lineage);
    drop(published.ledger_evidence);
    drop(root);
    drop(storage);
    assert_eq!(evidence.sequence(relation).unwrap().as_slice(), [2, 0, 1]);
    drop(evidence);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn controlled_typed_evidence_preserves_actual_prefix_and_rolls_back_the_rejected_block() {
    for records in [false, true] {
        for cancelled in [false, true] {
            let account = test_account(&test_factory());
            let token = CancellationToken::new();
            let mut root = Root::new();
            let work_limit = if cancelled { u64::MAX } else { 2 };
            let (ledger, start, keys) = test_operation_plan(u64::MAX, work_limit, work_limit, 1);
            let operation = RetainedStoreOperation::try_start(
                &mut root,
                OperationControl::default().with_cancellation(token.clone()),
                ledger,
                &account,
                start,
            )
            .unwrap();
            let writer = RetainedStoreWriterPlan::new(
                keys.phase,
                keys.dimension,
                keys.dimension,
                RetainedStoreBatchLimits::new(2, 1).unwrap(),
            );
            let evidence_plan = RetainedStoreBlockTablePlan::new(writer, 1, 1).unwrap();
            let mut output = operation
                .try_output_assembly(policy(keys), Some(evidence_plan))
                .unwrap();
            let before = account.snapshot();
            let mut completed = 0;
            let error = if records {
                output
                    .ordinary()
                    .try_retain_outcome_evidence_records_controlled(
                        RecordPlan::new(32, 32).unwrap(),
                        keys.work_dimension,
                        EvidenceTag,
                        |writer, control| {
                            for row_index in 0..32_u32 {
                                writer.write_row_controlled(|row| {
                                    for field in 0..32_u32 {
                                        control.run_unit(|| {
                                            row.write_scalar(row_index * 32 + field)?;
                                            completed += 1;
                                            Ok(())
                                        })?;
                                        if cancelled && completed == 256 {
                                            token.cancel();
                                        }
                                    }
                                    Ok(())
                                })?;
                            }
                            Ok(())
                        },
                    )
                    .unwrap_err()
            } else {
                output
                    .ordinary()
                    .try_retain_outcome_evidence_sequence_controlled(
                        SequencePlan::<u32>::new(1024).unwrap(),
                        keys.work_dimension,
                        EvidenceTag,
                        |writer, control| {
                            for value in 0..1024_u32 {
                                control.run_unit(|| {
                                    writer.push(value)?;
                                    completed += 1;
                                    Ok(())
                                })?;
                                if cancelled && completed == 256 {
                                    token.cancel();
                                }
                            }
                            Ok(())
                        },
                    )
                    .unwrap_err()
            };
            if cancelled {
                assert!(matches!(error, StoreRuntimeError::Control(_)));
                assert_eq!(completed, 256);
            } else {
                assert!(matches!(
                    error,
                    StoreRuntimeError::Ledger(LedgerCause::LimitExceeded { .. })
                ));
                assert_eq!(completed, 2);
            }
            let work = output
                .inner
                .raw
                .loan()
                .test_dimension_evidence(keys.work_dimension)
                .unwrap();
            assert_eq!(work.consumed(), completed);
            assert_eq!(work.attempted(), completed + u64::from(!cancelled));
            assert_eq!(output.ordinary().outcome_evidence_len(), 0);
            let after = account.snapshot();
            assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
            assert_eq!(
                after.live_retained_allocations(),
                before.live_retained_allocations()
            );
            assert!(!after.poisoned());
            let fallback = output.reject(57).unwrap().handoff();
            let StoreTerminalCause::Failure(cause) =
                fallback.ledger_evidence.header().terminal_cause()
            else {
                panic!("controlled evidence rejection must retain its original failure");
            };
            assert_eq!(
                cause.class(),
                if cancelled {
                    StorePreparationFailureClass::Control
                } else {
                    StorePreparationFailureClass::Ledger
                }
            );
            drop(fallback);
            drop(root);
            assert!(!account.snapshot().poisoned());
            assert_eq!(account.snapshot().live_retained_allocations(), 0);
        }
    }
}

fn finite_policy(
    dimensions: [StoreDimensionKey; 6],
    phases: [StorePhaseKey; 3],
) -> StoreOutputPolicy {
    StoreOutputPolicy {
        phase: phases[2],
        work_dimension: dimensions[0],
        scratch_dimension: dimensions[0],
        retained_dimension: dimensions[1],
        output_dimension: dimensions[4],
        evidence_dimension: dimensions[4],
        semantic_bytes_dimension: None,
    }
}

#[test]
fn finite_typed_success_uses_original_numeric_root_and_real_owner() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let (ledger, start, dimensions, phases) = finite::tests::plans();
    let policy = finite_policy(dimensions, phases);
    let mut root = FiniteStoreInvocationRoot::<TestOwner, TestProgress, TestUnit>::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let operation = root
        .bind_output(&mut entry, OperationControl::default(), ledger, start)
        .unwrap()
        .attach()
        .unwrap();
    let mut output = operation.try_output_assembly(policy, None).unwrap();
    let (storage, origin) = output
        .with_output_execution::<_, StoreRuntimeError>(policy, None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let published = output
        .issue_finalization(origin, None, progress())
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(storage.as_ref().values, [11, 17, 23]);
    assert_eq!(
        published
            .facts
            .dimension(dimensions[4])
            .unwrap()
            .committed_canonical_output(),
        1
    );
    drop(root);
    drop(storage);
    drop(published);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn finite_typed_evidence_is_bound_before_control_and_handed_off_without_projection() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let polls = Arc::new(AtomicUsize::new(0));
    let (ledger, start, dimensions, phases) = finite::tests::plans_with_failure_work(2, 0, 0);
    let policy = finite_policy(dimensions, phases);
    let mut root = FiniteStoreInvocationRoot::<TestOwner, TestProgress, TestUnit>::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let operation = root
        .bind_output(
            &mut entry,
            OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
            ledger,
            start,
        )
        .unwrap()
        .attach()
        .unwrap();
    let writer = RetainedStoreWriterPlan::new(
        phases[2],
        dimensions[0],
        dimensions[1],
        RetainedStoreBatchLimits::new(3, 1).unwrap(),
    );
    let evidence_plan = RetainedStoreBlockTablePlan::new(writer, 2, 2).unwrap();
    let mut assembly = operation
        .try_output_assembly(policy, Some(evidence_plan))
        .unwrap();
    let relation = assembly
        .ordinary()
        .try_retain_outcome_evidence_sequence_controlled(
            SequencePlan::<u32>::new(3).unwrap(),
            policy.work_dimension,
            EvidenceTag,
            |writer, control| {
                for value in [2, 0, 1] {
                    control.run_unit(|| writer.push(value))?;
                }
                Ok(())
            },
        )
        .unwrap();
    let evidence_root = assembly
        .ordinary()
        .try_retain_outcome_evidence_records_controlled(
            RecordPlan::new(1, 1).unwrap(),
            policy.work_dimension,
            EvidenceTag,
            |writer, control| {
                writer.write_row_controlled(|row| {
                    control.run_unit(|| row.write_sequence_ref(relation))
                })
            },
        )
        .unwrap();
    let (storage, origin) = assembly
        .with_output_execution::<_, StoreRuntimeError>(policy, None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let seal = assembly
        .validate_typed_evidence(evidence_root, |session, root| {
            session.records(root).is_some()
                && session
                    .sequence(relation)
                    .is_some_and(|values| values.as_slice() == [2, 0, 1])
        })
        .unwrap();
    let permit = assembly
        .issue_finalization_with_evidence(origin, seal, progress())
        .unwrap();
    let final_polls = polls.load(Ordering::SeqCst);
    let (lineage, evidence, facts) = permit.commit().unwrap();
    assert_eq!(polls.load(Ordering::SeqCst), final_polls);
    assert!(lineage.account().is_same_account(&account));
    assert_eq!(evidence.root_ref(), evidence_root);
    let dimension = facts.dimension(dimensions[4]).unwrap();
    assert_eq!(dimension.committed_canonical_output(), 1);
    assert_eq!(dimension.published_outcome_evidence(), 2);
    drop(root);
    drop(storage);
    drop(lineage);
    assert_eq!(evidence.sequence(relation).unwrap().as_slice(), [2, 0, 1]);
    drop(evidence);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn finite_typed_evidence_generation_rejection_discards_owners_before_original_fallback() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let polls = Arc::new(AtomicUsize::new(0));
    let (ledger, start, dimensions, phases) = finite::tests::plans();
    let policy = finite_policy(dimensions, phases);
    let mut root = FiniteStoreInvocationRoot::<TestOwner, TestProgress, TestUnit>::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let operation = root
        .bind_output(
            &mut entry,
            OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
            ledger,
            start,
        )
        .unwrap()
        .attach()
        .unwrap();
    let writer = RetainedStoreWriterPlan::new(
        phases[2],
        dimensions[0],
        dimensions[1],
        RetainedStoreBatchLimits::new(2, 1).unwrap(),
    );
    let evidence_plan = RetainedStoreBlockTablePlan::new(writer, 1, 1).unwrap();
    let mut assembly = operation
        .try_output_assembly(policy, Some(evidence_plan))
        .unwrap();
    let evidence_root = assembly
        .ordinary()
        .try_retain_outcome_evidence_sequence(
            SequencePlan::<u32>::new(1).unwrap(),
            EvidenceTag,
            |writer| writer.extend_from_slice(&[29]),
        )
        .unwrap();
    let (storage, origin) = assembly
        .with_output_execution::<_, StoreRuntimeError>(policy, None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let seal = assembly
        .validate_typed_evidence(evidence_root, |session, root| {
            session
                .sequence(root)
                .is_some_and(|values| values.as_slice() == [29])
        })
        .unwrap();
    let permit = assembly
        .issue_finalization_with_evidence(origin, seal, progress())
        .unwrap();
    let final_polls = polls.load(Ordering::SeqCst);
    drop(storage);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    let fallback = permit.reject(99).unwrap().handoff();
    assert_eq!(polls.load(Ordering::SeqCst), final_polls);
    assert_eq!(fallback.fallback.value().code(), 23);
    assert_eq!(
        fallback
            .facts
            .dimension(dimensions[4])
            .unwrap()
            .committed_canonical_output(),
        0
    );
    drop(root);
    drop(fallback);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn finite_final_cancellation_keeps_original_control_domain_and_root_residue() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let token = CancellationToken::new();
    let (ledger, start, dimensions, phases) = finite::tests::plans();
    let policy = finite_policy(dimensions, phases);
    let mut root = FiniteStoreInvocationRoot::<TestOwner, TestProgress, TestUnit>::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let mut operation = root
        .bind_output(
            &mut entry,
            OperationControl::default().with_cancellation(token.clone()),
            ledger,
            start,
        )
        .unwrap()
        .attach()
        .unwrap();
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(policy, None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let writer = RetainedStoreWriterPlan::new(
        phases[2],
        dimensions[0],
        dimensions[1],
        RetainedStoreBatchLimits::new(2, 1).unwrap(),
    );
    let evidence_plan = RetainedStoreBlockTablePlan::new(writer, 1, 1).unwrap();
    let mut assembly = operation
        .try_output_assembly(policy, Some(evidence_plan))
        .unwrap();
    let evidence_root = assembly
        .ordinary()
        .try_retain_outcome_evidence_sequence(
            SequencePlan::<u32>::new(1).unwrap(),
            EvidenceTag,
            |writer| writer.extend_from_slice(&[29]),
        )
        .unwrap();
    let seal = assembly
        .validate_typed_evidence(evidence_root, |session, root| {
            session
                .sequence(root)
                .is_some_and(|values| values.as_slice() == [29])
        })
        .unwrap();
    token.cancel();
    let error = match assembly.issue_finalization_with_evidence(origin, seal, progress()) {
        Ok(_) => panic!("finite cancellation was ignored"),
        Err(error) => error,
    };
    drop(root);
    assert!(error.domain().unwrap().owns_dimension(dimensions[4]));
    assert!(error.original_freeze_control().is_some());
    assert!(error.has_residue());
    drop(storage);
    drop(error);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn finite_dormant_read_only_keeps_actual_work_and_never_publishes_primary_output() {
    let account = test_account(&test_factory());
    let (ledger, start, dimensions, _) = finite::tests::plans();
    let mut root = FiniteStoreInvocationRoot::<TestOwner, TestProgress, TestUnit>::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let mut bound = root
        .bind_output(&mut entry, OperationControl::default(), ledger, start)
        .unwrap();
    bound
        .with_action_execution::<_, StoreRuntimeError>(dimensions[0], |actions| {
            actions.begin_action(13)?;
            actions.complete_action()
        })
        .unwrap();
    let pending = bound.defer_until_body_cleanup(None).unwrap();
    let facts = root
        .finish_output_unattached(pending, &mut entry, progress())
        .unwrap();
    assert_eq!(facts.dimension(dimensions[0]).unwrap().consumed(), 1);
    assert_eq!(
        facts
            .dimension(dimensions[4])
            .unwrap()
            .committed_canonical_output(),
        0
    );
    drop(root);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn retained_names_charge_semantic_bytes_once_and_unconfigured_dimension_skips() {
    for configured in [false, true] {
        let account = test_account(&test_factory());
        let mut root = Root::new();
        let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        let mut operation = RetainedStoreOperation::try_start(
            &mut root,
            OperationControl::default(),
            ledger,
            &account,
            start,
        )
        .unwrap();
        let mut policy = policy(keys);
        policy.semantic_bytes_dimension = configured.then_some(keys.work_dimension);
        let storage = operation
            .with_output_execution::<_, StoreRuntimeError>(policy, None, |execution| {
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
                    .map_err(StoreOutputStorageBuildError::<Infallible>::into_runtime)
            })
            .unwrap();
        let state = operation
            .producer_host()
            .dimension_state(keys.work_dimension)
            .unwrap();
        let expected = if configured { 8 } else { 4 };
        assert_eq!((state.attempted(), state.consumed()), (expected, expected));
        drop(storage);
        drop(operation.prepare_minimal_fallback(31).unwrap());
        drop(root);
        assert!(!account.snapshot().poisoned());
    }
}

#[test]
fn retained_names_budget_rejects_before_physical_admission_and_prepare() {
    let account = test_account(&test_factory());
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    operation
        .producer_host()
        .tighten_dimension_policy(
            keys.work_dimension,
            DimensionPolicy::reservable_bytes(3, 3, u64::MAX, u64::MAX)
                .with_published_outcome_evidence_limit(u64::MAX),
        )
        .unwrap();
    let before = account.snapshot().live_retained_allocations();
    let mut prepared = false;
    let rejected =
        operation.with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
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
                .map_err(StoreOutputStorageBuildError::<Infallible>::into_runtime)
        });
    assert!(matches!(
        rejected,
        Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            class: crate::CounterClass::Attempted,
            dimension,
            value: 4,
            limit: 3,
        })) if dimension == keys.work_dimension
    ));
    assert!(!prepared);
    assert_eq!(account.snapshot().live_retained_allocations(), before);
    let state = operation
        .producer_host()
        .dimension_state(keys.work_dimension)
        .unwrap();
    assert_eq!((state.attempted(), state.consumed()), (4, 0));
    drop(operation.prepare_minimal_fallback(41).unwrap());
    drop(root);
    assert!(!account.snapshot().poisoned());
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn parser_rejection_runs_final_control_and_preserves_the_original_fallback() {
    use StorePreparationFailureClass::{Control, Ledger, Requested};

    for prior in [None, Some(Requested), Some(Ledger)] {
        for cancelled in [false, true] {
            let account = test_account(&test_factory());
            let token = CancellationToken::new();
            let mut root = Root::new();
            let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
            let mut operation = RetainedStoreOperation::try_start(
                &mut root,
                OperationControl::default().with_cancellation(token.clone()),
                ledger,
                &account,
                start,
            )
            .unwrap();
            operation.check_execution_running().unwrap();
            if prior == Some(Ledger) {
                assert!(matches!(
                    operation.admit_service_work([keys.work_dimension], [u64::MAX]),
                    Err(StoreRuntimeError::Ledger(_))
                ));
            }
            if prior.is_some() {
                operation.record_requested_failure(57);
                assert!(matches!(
                    operation.check_execution_running(),
                    Err(StoreRuntimeError::FallbackOnly)
                ));
            }
            if cancelled {
                token.cancel();
            }
            let (fallback, control) = operation
                .prepare_minimal_fallback_with_progress(61, progress())
                .unwrap();
            assert_eq!(control.is_some(), cancelled);
            if let Some(control) = control {
                assert!(matches!(control, ControlCause::Cancelled { .. }));
            }
            let published = fallback.handoff();
            assert_eq!(published.fallback.value().code(), 91);
            let StoreTerminalCause::Failure(failure) =
                published.ledger_evidence.header().terminal_cause()
            else {
                panic!("parser rejection must publish a failure terminal");
            };
            let expected = if prior == Some(Ledger) {
                Ledger
            } else if cancelled {
                Control
            } else {
                Requested
            };
            assert_eq!(failure.class(), expected);
            if expected == Requested && prior == Some(Requested) {
                assert_eq!(failure.code(), 57);
            } else if prior.is_none() && !cancelled {
                assert_eq!(failure.code(), 61);
            }
            assert_eq!(
                published
                    .ledger_evidence
                    .dimension(keys.dimension)
                    .unwrap()
                    .committed_canonical_output(),
                0
            );
            drop(published);
            drop(root);
            assert!(!account.snapshot().poisoned());
            assert_eq!(account.snapshot().live_retained_allocations(), 0);
        }
    }
}

#[test]
fn destination_denial_retains_the_original_ledger_cause_before_generation() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    operation
        .producer_host()
        .tighten_dimension_policy(
            keys.dimension,
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, 0, u64::MAX)
                .with_published_outcome_evidence_limit(u64::MAX),
        )
        .unwrap();
    let rejected = match operation
        .try_output_assembly(policy(keys), None)
        .unwrap()
        .issue_finalization(origin, None, progress())
    {
        Ok(_) => panic!("destination denial was ignored"),
        Err(rejected) => rejected,
    };
    assert!(matches!(rejected.cause(), StoreRuntimeError::Ledger(_)));
    drop(storage);
    let fallback = rejected.reject(41).unwrap().handoff();
    assert_eq!(
        fallback
            .ledger_evidence
            .dimension(keys.dimension)
            .unwrap()
            .committed_canonical_output(),
        0
    );
    drop(fallback);
    drop(root);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn zero_domain_evidence_still_rejects_unknown_and_foreign_evidence_dimensions() {
    for foreign in [false, true] {
        let account = test_account(&test_factory());
        let drops = Arc::new(AtomicUsize::new(0));
        let mut root = Root::new();
        let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        let mut operation = RetainedStoreOperation::try_start(
            &mut root,
            OperationControl::default(),
            ledger,
            &account,
            start,
        )
        .unwrap();
        let storage = operation
            .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
                build(execution, &drops)
            })
            .unwrap();
        let mut output_policy = policy(keys);
        let (foreign_ledger, _, foreign_keys) =
            test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        output_policy.evidence_dimension = if foreign {
            foreign_keys.dimension
        } else {
            keys.unregistered_dimension
        };
        let before = account.snapshot();
        let rejected = match operation.try_output_assembly(output_policy, None) {
            Ok(_) => panic!("an unadmitted zero-evidence destination must be rejected"),
            Err(error) => error,
        };
        if foreign {
            assert!(
                matches!(rejected.cause(), StoreRuntimeError::ForeignDimensionDomain { dimension }
                if *dimension == foreign_keys.dimension)
            );
        } else {
            assert!(matches!(
                rejected.cause(),
                StoreRuntimeError::InvalidPublicationPlan
            ));
        }
        assert_eq!(account.snapshot(), before);
        drop(storage);
        let fallback = rejected.reject(41).unwrap().handoff();
        assert_eq!(
            fallback
                .ledger_evidence
                .dimension(keys.dimension)
                .unwrap()
                .committed_canonical_output(),
            0
        );
        drop((fallback, root, foreign_ledger));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert!(!account.snapshot().poisoned());
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
    }
}

#[test]
fn typed_late_poison_before_eligibility_contains_after_fallback_discard() {
    for with_evidence in [false, true] {
        let account = test_account(&test_factory());
        let drops = Arc::new(AtomicUsize::new(0));
        let mut root = Root::new();
        let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        let mut operation = RetainedStoreOperation::try_start(
            &mut root,
            OperationControl::default(),
            ledger,
            &account,
            start,
        )
        .unwrap();
        let (storage, origin) = operation
            .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
                Ok((build(execution, &drops)?, execution.origin()))
            })
            .unwrap();
        let evidence_plan = with_evidence.then(|| {
            RetainedStoreBlockTablePlan::new(
                RetainedStoreWriterPlan::new(
                    keys.phase,
                    keys.dimension,
                    keys.dimension,
                    RetainedStoreBatchLimits::new(2, 1).unwrap(),
                ),
                1,
                1,
            )
            .unwrap()
        });
        let mut assembly = operation
            .try_output_assembly(policy(keys), evidence_plan)
            .unwrap();
        let evidence_root = with_evidence.then(|| {
            assembly
                .ordinary()
                .try_retain_outcome_evidence_sequence_controlled(
                    SequencePlan::<u32>::new(1).unwrap(),
                    keys.work_dimension,
                    EvidenceTag,
                    |writer, control| {
                        control.run_unit(|| writer.push(29))?;
                        Ok(())
                    },
                )
                .unwrap()
        });
        let seal = evidence_root.map(|root| {
            assembly
                .validate_evidence(root, |session, root| {
                    session
                        .sequence(root)
                        .is_some_and(|values| values.as_slice() == [29])
                })
                .unwrap()
        });
        let probe = assembly.inner.raw.loan().test_ledger_probe();
        let permit = assembly
            .issue_finalization(origin, seal, progress())
            .unwrap();
        assert_eq!(
            probe
                .dimension_evidence(keys.dimension)
                .unwrap()
                .committed_canonical_output(),
            0
        );
        let before = account.snapshot();
        crate::retained::reject_next_account_bound_commit();
        let error = match permit.commit() {
            Ok(_) => panic!("poison before eligibility must reject typed publication"),
            Err(error) => error,
        };
        assert!(matches!(
            error,
            StorePrepareError::FinalizationContainment(_)
        ));
        assert!(account.snapshot().poisoned());
        assert_eq!(
            account.snapshot().live_retained_allocations() + 1,
            before.live_retained_allocations()
        );
        assert!(!probe.is_available());
        assert_eq!(storage.as_ref().values, [11, 17, 23]);
        drop((storage, root));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn typed_eligibility_permit_commits_after_later_real_payload_drop_poison() {
    struct PanickingPayload;
    impl Drop for PanickingPayload {
        fn drop(&mut self) {
            panic!("typed eligibility payload drop probe");
        }
    }

    for with_evidence in [false, true] {
        let account = test_account(&test_factory());
        let drops = Arc::new(AtomicUsize::new(0));
        let mut root = Root::new();
        let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
        let mut operation = RetainedStoreOperation::try_start(
            &mut root,
            OperationControl::default(),
            ledger,
            &account,
            start,
        )
        .unwrap();
        let (storage, poisoner, origin) = operation
            .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
                let storage = build(execution, &drops)?;
                let poisoner = execution
                    .try_retain_storage([], 0, 0, |_| Ok((PanickingPayload, 0, 0)))
                    .map_err(StoreOutputStorageBuildError::<Infallible>::into_runtime)?;
                Ok((storage, poisoner, execution.origin()))
            })
            .unwrap();
        let evidence_plan = with_evidence.then(|| {
            RetainedStoreBlockTablePlan::new(
                RetainedStoreWriterPlan::new(
                    keys.phase,
                    keys.dimension,
                    keys.dimension,
                    RetainedStoreBatchLimits::new(2, 1).unwrap(),
                ),
                1,
                1,
            )
            .unwrap()
        });
        let mut assembly = operation
            .try_output_assembly(policy(keys), evidence_plan)
            .unwrap();
        let evidence_root = with_evidence.then(|| {
            assembly
                .ordinary()
                .try_retain_outcome_evidence_sequence_controlled(
                    SequencePlan::<u32>::new(1).unwrap(),
                    keys.work_dimension,
                    EvidenceTag,
                    |writer, control| {
                        control.run_unit(|| writer.push(29))?;
                        Ok(())
                    },
                )
                .unwrap()
        });
        let seal = evidence_root.map(|root| {
            assembly
                .validate_evidence(root, |session, root| {
                    session
                        .sequence(root)
                        .is_some_and(|values| values.as_slice() == [29])
                })
                .unwrap()
        });
        let probe = assembly.inner.raw.loan().test_ledger_probe();
        let permit = assembly
            .issue_finalization(origin, seal, progress())
            .unwrap();
        let before = account.snapshot();
        let entered = Arc::new(std::sync::Barrier::new(2));
        let resume = Arc::new(std::sync::Barrier::new(2));
        let (published, poisoned) = std::thread::scope(|scope| {
            let worker_entered = Arc::clone(&entered);
            let worker_resume = Arc::clone(&resume);
            let account = &account;
            let worker = scope.spawn(move || {
                worker_entered.wait();
                assert!(!probe.is_available());
                assert!(!account.snapshot().poisoned());
                assert_eq!(
                    account.snapshot().live_retained_allocations() + 1,
                    before.live_retained_allocations()
                );
                drop(poisoner);
                let poisoned = account.snapshot();
                assert!(poisoned.poisoned());
                worker_resume.wait();
                poisoned
            });
            crate::retained::install_publication_eligibility_pause(entered, resume);
            let published = permit.commit().unwrap();
            (published, worker.join().unwrap())
        });
        assert_eq!(
            published
                .ledger_evidence
                .dimension(keys.dimension)
                .unwrap()
                .committed_canonical_output(),
            1
        );
        assert_eq!(published.outcome_evidence.is_some(), with_evidence);
        assert_eq!(
            published
                .ledger_evidence
                .dimension(keys.dimension)
                .unwrap()
                .published_outcome_evidence(),
            1 + u64::from(with_evidence)
        );
        assert_eq!(account.snapshot(), poisoned);
        assert_eq!(storage.as_ref().values, [11, 17, 23]);
        assert!(published.lineage.account().is_same_account(&account));
        drop((published, root, storage));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn parser_pending_output_resumes_only_on_the_original_root_after_scratch_cleanup() {
    let account = test_account(&test_factory());
    let drops = Arc::new(AtomicUsize::new(0));
    let mut root = Root::new();
    let (ledger, start, keys) = test_operation_plan(u64::MAX, u64::MAX, u64::MAX, 1);
    let mut operation = RetainedStoreOperation::try_start(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let (storage, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(policy(keys), None, |execution| {
            Ok((build(execution, &drops)?, execution.origin()))
        })
        .unwrap();
    let output = operation.try_output_assembly(policy(keys), None).unwrap();
    let pending = match output.defer_until_body_cleanup(None) {
        Ok(pending) => pending,
        Err(_) => panic!("quiescent typed output did not defer"),
    };
    let (output, evidence) = root.resume_output(pending).unwrap();
    let published = output
        .issue_finalization(origin, evidence, progress())
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(
        published
            .ledger_evidence
            .dimension(keys.dimension)
            .unwrap()
            .committed_canonical_output(),
        1
    );
    drop(storage);
    drop(published);
    drop(root);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(!account.snapshot().poisoned());
}
