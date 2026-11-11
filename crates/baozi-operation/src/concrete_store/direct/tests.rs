use super::*;
use crate::LedgerLimits;
use crate::concrete_store::tests::{TestOwner, TestProgress, TestUnit, test_account, test_factory};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type TestOperation = DirectStoreOperation<TestOwner, TestProgress, TestUnit>;

fn operation(
    control: OperationControl<TestProgress, TestUnit>,
) -> (
    crate::PhysicalStorageAccountFactory,
    DirectStoreOperation<TestOwner, TestProgress, TestUnit>,
    StorePhaseKey,
    StoreDimensionKey,
    StoreDimensionKey,
) {
    let factory = test_factory();
    let (operation, phase, bytes, work) = try_operation(control, &factory, 1).unwrap();
    (factory, operation, phase, bytes, work)
}

fn try_operation(
    control: OperationControl<TestProgress, TestUnit>,
    factory: &crate::PhysicalStorageAccountFactory,
    output_limit: u64,
) -> Result<
    (
        TestOperation,
        StorePhaseKey,
        StoreDimensionKey,
        StoreDimensionKey,
    ),
    StoreRuntimeError,
> {
    let catalog = StoreSemanticCatalogId::new(*b"baozi-direct-tst", NonZeroU32::MIN);
    let domain = StoreKeyDomain::try_new(catalog).unwrap();
    let phase = domain
        .try_admit_phase(StorePhaseSemanticId::new(catalog, NonZeroU64::MIN))
        .unwrap();
    let bytes = domain
        .try_admit_dimension(StoreDimensionSemanticId::new(catalog, NonZeroU64::MIN))
        .unwrap();
    let work = domain
        .try_admit_dimension(StoreDimensionSemanticId::new(
            catalog,
            NonZeroU64::new(2).unwrap(),
        ))
        .unwrap();
    let limits = LedgerLimits::new(
        4096,
        [
            (
                bytes,
                DimensionPolicy::reservable_bytes(4096, 4096, output_limit, 4096),
            ),
            (work, DimensionPolicy::counter(128, 128, 0)),
        ],
    )
    .unwrap();
    let plan = StoreLedgerPlan::try_new(domain, limits, &[phase]).unwrap();
    let account = test_account(factory);
    let policy = StoreOutputPolicy {
        phase,
        work_dimension: work,
        scratch_dimension: bytes,
        retained_dimension: bytes,
        output_dimension: bytes,
        evidence_dimension: bytes,
        semantic_bytes_dimension: None,
    };
    let operation = DirectStoreOperation::try_new(
        control,
        plan,
        account,
        RetainedStoreSharePlan::new(work, work),
        policy,
    )?;
    Ok((operation, phase, bytes, work))
}

fn progress() -> crate::FinalProgress<TestProgress, TestUnit> {
    crate::FinalProgress::new(TestProgress::Build, TestUnit::Items, 1)
}

#[test]
fn startup_admits_failure_storage_before_polling_cancellation() {
    struct AlreadyCancelled(Arc<AtomicUsize>);

    impl crate::CancellationSignal for AlreadyCancelled {
        fn is_cancelled(&self) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            true
        }
    }

    let factory = test_factory();
    let polls = Arc::new(AtomicUsize::new(0));
    let control =
        OperationControl::default().with_cancellation(AlreadyCancelled(Arc::clone(&polls)));
    let (operation, _, _, _) = try_operation(control, &factory, 1).unwrap();
    assert_eq!(polls.load(Ordering::Relaxed), 0);
    let finished = operation
        .finish_output::<(), ()>(None, Some(17), progress(), || {
            panic!("a cancelled invocation never reserves a generation")
        })
        .unwrap();
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.control_cause,
        Some(crate::ControlCause::Cancelled { .. })
    ));
    assert!(polls.load(Ordering::Relaxed) > 0);
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn output_denial_precedes_generation_and_preserves_the_ledger_cause() {
    let factory = test_factory();
    let (mut operation, _, output, _) =
        try_operation(OperationControl::default(), &factory, 0).unwrap();
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError>(|execution| Ok(execution.origin()))
        .unwrap();
    let calls = AtomicUsize::new(0);
    let finished = operation
        .finish_output::<_, ()>(Some((origin, ())), None, progress(), || {
            calls.fetch_add(1, Ordering::Relaxed);
            Err(99)
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(finished.output.is_none());
    let StoreTerminalCause::Failure(cause) = finished.ledger_evidence.header().terminal_cause()
    else {
        panic!("a denied output must fail");
    };
    assert_eq!(cause.class(), StorePreparationFailureClass::Ledger);
    assert_eq!(
        finished
            .ledger_evidence
            .dimension(output)
            .unwrap()
            .committed(),
        0
    );
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn rejected_candidate_destruction_poison_returns_containment() {
    struct PanicOnDrop(Arc<AtomicUsize>);

    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
            panic!("retained candidate destructor failed");
        }
    }

    let factory = test_factory();
    let (mut operation, _, _, _) = try_operation(OperationControl::default(), &factory, 0).unwrap();
    let drops = Arc::new(AtomicUsize::new(0));
    let (candidate, origin) = operation
        .with_output_execution::<_, StoreRuntimeError>(|execution| {
            let candidate = execution
                .try_retain_storage::<_, u8, 0>([], 1, 0, |control| {
                    control.run_unit(|| ())?;
                    Ok((PanicOnDrop(Arc::clone(&drops)), 0, 0))
                })
                .map_err(|cause| match cause {
                    StoreOutputStorageBuildError::Runtime(cause) => cause,
                    StoreOutputStorageBuildError::Rejected(_) => unreachable!(),
                })?;
            Ok((candidate, execution.origin()))
        })
        .unwrap();
    let result = operation.finish_output(Some((origin, candidate)), None, progress(), || Ok(()));
    assert!(matches!(
        result,
        Err(StorePrepareError::FinalizationContainment(_))
    ));
    assert_eq!(drops.load(Ordering::Relaxed), 1);
}

#[test]
fn direct_startup_and_execution_need_no_retained_fallback_product() {
    let (_factory, mut operation, _, _, work) = operation(OperationControl::default());
    let backing = operation.account().snapshot();
    assert!(backing.live_retained_bytes() > 0);
    assert_eq!(backing.live_retained_allocations(), 2);
    let initial = operation.dimension_state(work).unwrap();
    let counters = operation
        .with_exclusive_execution::<_, StoreRuntimeError>(|execution| {
            let layout = execution.bind_group([work])?;
            let value = execution.run_action(layout, [3], 3, || 17)?;
            assert_eq!(value, 17);
            execution.work_counters(work)
        })
        .unwrap();
    assert_eq!(
        (counters.0, counters.1),
        (initial.attempted() + 3, initial.consumed() + 3)
    );
    assert_eq!(
        operation.account().snapshot().live_retained_allocations(),
        2
    );
}

#[test]
fn direct_execution_observes_cancellation_before_the_action() {
    let cancellation = crate::CancellationToken::new();
    let (_factory, mut operation, _, _, work) =
        operation(OperationControl::default().with_cancellation(cancellation.clone()));
    cancellation.cancel();
    let mut called = false;
    let result = operation.with_exclusive_execution::<_, StoreRuntimeError>(|execution| {
        let layout = execution.bind_group([work])?;
        execution.run_action(layout, [1], 1, || called = true)
    });
    assert!(matches!(result, Err(StoreRuntimeError::Control(_))));
    assert!(!called);
    assert_eq!(
        operation.account().snapshot().live_retained_allocations(),
        2
    );
}

#[test]
fn direct_storage_uses_the_existing_physical_owner_after_execution_ends() {
    let (factory, mut operation, phase, bytes, _) = operation(OperationControl::default());
    let storage = operation
        .with_exclusive_execution::<_, StoreRuntimeError>(|execution| {
            execution.allocate_bytes(phase, bytes, 4)
        })
        .unwrap();
    assert!(storage.as_ref().is_empty());
    assert!(storage.as_ref().capacity() >= 4);
    assert!(operation.account().snapshot().live_retained_bytes() >= 4);
    drop(operation);
    assert!(storage.as_ref().capacity() >= 4);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(storage);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn consuming_failure_releases_terminal_storage_after_escaped_scratch() {
    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("candidate cleanup failed");
        }
    }

    for unwind in [false, true] {
        let (factory, mut operation, phase, bytes, _) = operation(OperationControl::default());
        let origin = operation
            .with_output_execution::<_, StoreRuntimeError>(|execution| Ok(execution.origin()))
            .unwrap();
        let scratch = operation
            .with_exclusive_execution::<_, StoreRuntimeError>(|execution| {
                execution.allocate_bytes(phase, bytes, 4)
            })
            .unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation.finish_output(
                unwind.then(|| (origin, PanicOnDrop)),
                Some(17),
                progress(),
                || Ok(()),
            )
        }));
        if unwind {
            assert!(result.is_err());
        } else {
            assert!(matches!(
                result,
                Ok(Err(StorePrepareError::FinalizationContainment(_)))
            ));
        }
        drop(result);
        drop(scratch);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn caught_extension_panic_rejects_a_previously_staged_candidate() {
    let (factory, mut operation, _, output, work) = operation(OperationControl::default());
    let origin = operation
        .with_output_execution::<_, StoreRuntimeError>(|execution| Ok(execution.origin()))
        .unwrap();
    let result: Result<(), StoreRuntimeError> = operation.with_exclusive_execution(|execution| {
        let layout = execution.bind_group([work])?;
        let caught = execution.run_extension(layout, [1], 1, || panic!("extension failed"))?;
        assert!(matches!(caught, StoreExtensionResult::Panicked));
        Ok(())
    });
    assert!(result.is_err());
    let generations = AtomicUsize::new(0);
    let finished = operation
        .finish_output(Some((origin, ())), None, progress(), || {
            generations.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .unwrap();
    assert_eq!(generations.load(Ordering::Relaxed), 0);
    assert!(finished.output.is_none());
    assert!(matches!(
        finished.ledger_evidence.header().terminal_cause(),
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::ProductGraph
    ));
    assert_eq!(
        finished
            .ledger_evidence
            .dimension(output)
            .unwrap()
            .committed(),
        0
    );
    drop(finished);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
