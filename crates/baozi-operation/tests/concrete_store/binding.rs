#![allow(
    clippy::result_large_err,
    reason = "tests preserve the actual inline startup and invocation errors"
)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
use baozi_operation::__retained_store_integration::authority::{
    PreparedStoreEvidenceOnlyOutcome, RetainedStorage,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, ProgressDecision, ProgressEvent,
};

use super::*;

fn binding_plans() -> (StoreLedgerPlan, RetainedStoreStartPlan, TestKeys) {
    let TestVocabulary { domain, keys } = test_vocabulary();
    let failure_work = unbounded_failure_terminal_work(keys);
    let storage_work_limit = failure_work.ordinary_attempted_work_limit() - 16;
    let storage_policy = DimensionPolicy::reservable_bytes(
        storage_work_limit,
        storage_work_limit,
        u64::MAX,
        u64::MAX,
    )
    .with_published_outcome_evidence_limit(u64::MAX);
    let limits = LedgerLimits::new(
        u64::MAX,
        [
            (keys.dimension, storage_policy),
            (keys.other_dimension, DimensionPolicy::counter(16, 16, 0)),
            (
                keys.failure_terminal_dimension,
                failure_work.requirement().dimension_policy(),
            ),
        ],
    )
    .unwrap();
    let ledger = StoreLedgerPlan::try_new(domain, limits, &[keys.phase]).unwrap();
    let start = RetainedStoreStartPlan::new(
        writer_plan(keys, TEST_TERMINAL_ATTRIBUTION_SLOTS, 8),
        RetainedStoreSharePlan::new(keys.dimension, keys.dimension),
        StoreFallbackEnvelope::new(91),
        keys.dimension,
        TEST_FALLBACK_OUTCOME_EVIDENCE,
        keys.dimension,
        TEST_SNAPSHOT_OUTCOME_EVIDENCE,
        failure_work,
    );
    (ledger, start, keys)
}

#[derive(Clone, Default)]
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
fn real_prework_and_live_scratch_survive_attachment_and_the_next_action() {
    let factory = factory(1);
    let account = account(&factory);
    let signal = CountedCancellation::default();
    let progress_calls = Arc::new(AtomicUsize::new(0));
    let observed_progress = Arc::clone(&progress_calls);
    let control = OperationControl::default()
        .with_cancellation(signal.clone())
        .with_progress_observer(move |event: ProgressEvent<TestProgress, TestUnit>| {
            assert_eq!(event.phase(), TestProgress::Build);
            assert_eq!(event.unit(), TestUnit::Items);
            assert_eq!(event.completed(), 1);
            observed_progress.fetch_add(1, Ordering::SeqCst);
            ProgressDecision::Continue
        });
    let mut invocation_root = TestInvocationRoot::new();
    let (ledger, start, keys) = binding_plans();
    let mut bound =
        TestOperation::bind(&mut invocation_root, control, ledger, &account, start).unwrap();
    let before_prework = account.snapshot();
    let mut output = [0; 4];
    let (scratch, before_attachment) = bound
        .with_exclusive_execution::<_, StoreInvocationError>(|context| {
            let scratch = context.allocate_bytes(keys.phase, keys.dimension, 5)?;
            let capacity = scratch.as_ref().capacity() as u64;
            assert_eq!(
                physical_delta(before_prework, account.snapshot()),
                (capacity, 1)
            );
            context.report_progress(TestProgress::Build, TestUnit::Items, 1, Some(1))?;
            let layout = context.bind_group([keys.other_dimension])?;
            let before_actions = signal.polls.load(Ordering::SeqCst);
            context.run_action(layout, [1], 128, || output[0] = 17)?;
            context.run_action(layout, [1], 128, || output[1] = 29)?;
            assert_eq!(signal.polls.load(Ordering::SeqCst), before_actions);
            context.run_action(layout, [1], 1, || output[2] = 41)?;
            assert_eq!(signal.polls.load(Ordering::SeqCst), before_actions + 1);
            assert_eq!(context.work_counters(keys.other_dimension)?, (3, 3, 0));
            assert_eq!(context.work_counters(keys.dimension)?, (2, 2, 0));
            Ok((scratch, context.dimension_state(keys.dimension)?))
        })
        .unwrap();
    let capacity = scratch.as_ref().capacity() as u64;
    let before_startup = account.snapshot();
    assert_eq!(output, [17, 29, 41, 0]);
    assert_eq!(progress_calls.load(Ordering::SeqCst), 1);
    assert_eq!(before_attachment.live_bytes(), capacity);

    let mut operation = bound.attach().unwrap();
    let after_startup = account.snapshot();
    let attached = operation
        .producer_host()
        .dimension_state(keys.dimension)
        .unwrap();
    assert_eq!(attached.attempted(), before_attachment.attempted() + 8);
    assert_eq!(attached.consumed(), before_attachment.consumed() + 8);
    assert!(attached.live_bytes() > before_attachment.live_bytes());
    assert!(after_startup.live_retained_bytes() > before_startup.live_retained_bytes());
    assert!(after_startup.live_retained_allocations() > before_startup.live_retained_allocations());
    assert_eq!(progress_calls.load(Ordering::SeqCst), 1);

    let polls_before_child = signal.polls.load(Ordering::SeqCst);
    operation
        .with_exclusive_execution::<_, StoreInvocationError>(|context| {
            assert_eq!(signal.polls.load(Ordering::SeqCst), polls_before_child + 1);
            assert_eq!(context.work_counters(keys.other_dimension)?, (3, 3, 0));
            assert_eq!(context.work_counters(keys.dimension)?, (10, 10, 0));
            assert_eq!(context.dimension_state(keys.dimension)?, attached);
            let layout = context.bind_group([keys.other_dimension])?;
            context.run_action(layout, [2], 7, || {
                assert_eq!(scratch.as_ref().capacity() as u64, capacity);
                output[3] = 53;
            })?;
            assert_eq!(context.work_counters(keys.other_dimension)?, (5, 5, 0));
            assert_eq!(context.work_counters(keys.dimension)?, (10, 10, 0));
            Ok(())
        })
        .unwrap();
    assert_eq!(signal.polls.load(Ordering::SeqCst), polls_before_child + 2);
    assert_eq!(output, [17, 29, 41, 53]);
    assert_eq!(account.snapshot(), after_startup);
    drop(scratch);
    assert_eq!(
        physical_delta(account.snapshot(), after_startup),
        (capacity, 1)
    );
    assert_eq!(
        operation
            .producer_host()
            .dimension_state(keys.dimension)
            .unwrap()
            .live_bytes(),
        attached.live_bytes() - capacity
    );
    let prepared = operation
        .prepare_evidence_only_success(final_progress())
        .unwrap();
    let PreparedStoreEvidenceOnlyOutcome::Success(prepared) = prepared else {
        panic!("completed prework and released scratch must allow publication");
    };
    let evidence = prepared.handoff().ledger_evidence;
    let work = evidence.dimension(keys.other_dimension).unwrap();
    assert_eq!((work.attempted(), work.consumed()), (5, 5));
    drop(evidence);
    drop(invocation_root);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn bound_action_regions_keep_their_actual_work_and_control_debt_through_attachment() {
    let factory = factory(1);
    let account = account(&factory);
    let signal = CountedCancellation::default();
    let (ledger, start, keys) = binding_plans();
    let mut root = TestInvocationRoot::new();
    let mut bound = TestOperation::bind(
        &mut root,
        OperationControl::default().with_cancellation(signal.clone()),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let before = account.snapshot();
    let mut output = [0; 4];
    bound
        .with_action_execution::<_, StoreRuntimeError>(keys.other_dimension, |actions| {
            for (index, cost) in [128, 128, 1].into_iter().enumerate() {
                actions.begin_action(cost)?;
                output[index] = index + 1;
                actions.complete_action()?;
            }
            assert_eq!(actions.work_counters(keys.other_dimension)?, (3, 3, 0));
            Ok(())
        })
        .unwrap();
    assert_eq!(signal.polls.load(Ordering::SeqCst), 3);
    assert_eq!(account.snapshot(), before);
    let mut operation = bound.attach().unwrap();
    assert_eq!(signal.polls.load(Ordering::SeqCst), 3);
    operation
        .with_action_execution::<_, StoreRuntimeError>(keys.other_dimension, |actions| {
            assert_eq!(actions.work_counters(keys.other_dimension)?, (3, 3, 0));
            actions.begin_action(1)?;
            output[3] = 4;
            actions.complete_action()?;
            Ok(())
        })
        .unwrap();
    assert_eq!(signal.polls.load(Ordering::SeqCst), 5);
    assert_eq!(output, [1, 2, 3, 4]);
    let PreparedStoreEvidenceOnlyOutcome::Success(prepared) = operation
        .prepare_evidence_only_success(final_progress())
        .unwrap()
    else {
        panic!("bound and attached action regions completed their actual work");
    };
    let evidence = prepared.handoff().ledger_evidence;
    let units = evidence.dimension(keys.other_dimension).unwrap();
    assert_eq!((units.attempted(), units.consumed()), (4, 4));
    drop(evidence);
    drop(root);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn ignored_bound_action_error_prevents_following_work_and_attachment() {
    let factory = factory(1);
    let account = account(&factory);
    let (ledger, start, keys) = binding_plans();
    let mut root = TestInvocationRoot::new();
    let mut bound = TestOperation::bind(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let before = account.snapshot();
    assert!(matches!(
        bound.with_action_execution::<(), StoreRuntimeError>(keys.other_dimension, |actions| {
            actions.begin_action(1)?;
            actions.complete_action()?;
            Err(StoreRuntimeError::InvalidSourceSlot)
        },),
        Err(StoreRuntimeError::InvalidSourceSlot)
    ));
    let called = Cell::new(false);
    assert!(matches!(
        bound.with_action_execution::<_, StoreRuntimeError>(keys.other_dimension, |_| {
            called.set(true);
            Ok(())
        },),
        Err(StoreRuntimeError::FallbackOnly)
    ));
    assert!(!called.get());
    assert!(matches!(
        bound.attach(),
        Err(RetainedStoreStartError::Runtime(
            StoreRuntimeError::OwnershipUnverified
        ))
    ));
    drop(root);
    assert_eq!(account.snapshot(), before);
}

#[derive(Debug)]
enum PreworkError {
    Runtime(StoreInvocationError),
    Semantic { code: u32, identity: Rc<()> },
}

impl From<StoreInvocationError> for PreworkError {
    fn from(cause: StoreInvocationError) -> Self {
        Self::Runtime(cause)
    }
}

#[test]
fn ignored_prework_semantic_error_preserves_its_identity_and_prevents_attachment() {
    let factory = factory(1);
    let account = account(&factory);
    let mut invocation_root = TestInvocationRoot::new();
    let (ledger, start, keys) = binding_plans();
    let mut bound = TestOperation::bind(
        &mut invocation_root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let physical_before = account.snapshot();
    let identity = Rc::new(());
    let mut output = [0; 3];
    let result = bound.with_exclusive_execution::<_, PreworkError>(|context| {
        let layout = context.bind_group([keys.other_dimension])?;
        context.run_action(layout, [1], 7, || output[0] = 17)?;
        let result =
            context.run_fallible_action(layout, [1], 11, || -> Result<(), PreworkError> {
                output[1] = 29;
                Err(PreworkError::Semantic {
                    code: 41,
                    identity: Rc::clone(&identity),
                })
            })?;
        assert_eq!(context.work_counters(keys.other_dimension)?, (2, 1, 0));
        result
    });
    match result {
        Err(PreworkError::Semantic {
            code: 41,
            identity: returned,
        }) => {
            assert!(Rc::ptr_eq(&returned, &identity));
        }
        Err(PreworkError::Runtime(cause)) => panic!("cleanup replaced the callback error: {cause}"),
        other => panic!("unexpected prework result: {other:?}"),
    }
    let next_callback = Cell::new(false);
    assert!(matches!(
        bound.with_exclusive_execution::<_, StoreInvocationError>(|_| {
            next_callback.set(true);
            Ok(())
        }),
        Err(StoreRuntimeError::FallbackOnly)
    ));
    assert!(matches!(
        bound.attach(),
        Err(RetainedStoreStartError::Runtime(
            StoreRuntimeError::OwnershipUnverified
        ))
    ));
    assert!(!next_callback.get());
    assert_eq!(output, [17, 29, 0]);
    assert_eq!(account.snapshot(), physical_before);
    drop(invocation_root);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn caught_prework_unwind_keeps_the_completed_prefix_and_prevents_attachment() {
    let factory = factory(1);
    let account = account(&factory);
    let mut root = TestInvocationRoot::new();
    let (ledger, start, keys) = binding_plans();
    let mut bound = TestOperation::bind(
        &mut root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let before = account.snapshot();
    let mut written = [false; 3];
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bound.with_exclusive_execution::<_, StoreInvocationError>(|work| {
            let scratch = work.allocate_bytes(keys.phase, keys.dimension, 5)?;
            let layout = work.bind_group([keys.other_dimension])?;
            work.run_action(layout, [1], 1, || written[0] = true)?;
            work.run_action(layout, [1], 1, || {
                std::hint::black_box(&scratch);
                written[1] = true;
                panic!("bound prework callback");
            })
        })
    }));
    assert!(panic.is_err());
    assert_eq!(physical_delta(before, account.snapshot()), (0, 0));
    assert!(matches!(
        bound.with_exclusive_execution::<_, StoreInvocationError>(|_| {
            written[2] = true;
            Ok(())
        }),
        Err(StoreRuntimeError::FallbackOnly)
    ));
    assert!(matches!(
        bound.attach(),
        Err(RetainedStoreStartError::Runtime(
            StoreRuntimeError::OwnershipUnverified
        ))
    ));
    assert_eq!(written, [true, true, false]);
    drop(root);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

struct BoundReturnedOwner {
    storage: Option<RetainedStorage<Vec<u8>>>,
    drops: Rc<Cell<usize>>,
}

impl Drop for BoundReturnedOwner {
    fn drop(&mut self) {
        drop(self.storage.take());
        self.drops.set(self.drops.get() + 1);
        panic!("rejected bound prework result drop");
    }
}

#[test]
fn rejected_prework_result_drop_unwind_preserves_cancellation_and_releases_storage_once() {
    let factory = factory(1);
    let account = account(&factory);
    let signal = CountedCancellation::default();
    let (ledger, start, keys) = binding_plans();
    let mut root = TestInvocationRoot::new();
    let mut bound = TestOperation::bind(
        &mut root,
        OperationControl::default().with_cancellation(signal.clone()),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let before = account.snapshot();
    let drops = Rc::new(Cell::new(0));
    let returned = Cell::new(false);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let result = bound.with_exclusive_execution::<_, StoreInvocationError>(|work| {
            let storage = work.allocate_bytes(keys.phase, keys.dimension, 5)?;
            let layout = work.bind_group([keys.other_dimension])?;
            let owner = work.run_action(layout, [1], 1, || BoundReturnedOwner {
                storage: Some(storage),
                drops: Rc::clone(&drops),
            })?;
            signal.token.cancel();
            Ok(owner)
        });
        returned.set(true);
        drop(result);
    }));
    assert!(panic.is_err());
    assert!(
        !returned.get(),
        "the region must reject and drop its result before returning"
    );
    assert_eq!(drops.get(), 1);
    assert_eq!(physical_delta(before, account.snapshot()), (0, 0));
    let called = Cell::new(false);
    assert!(matches!(
        bound.with_exclusive_execution::<_, StoreInvocationError>(|_| {
            called.set(true);
            Ok(())
        }),
        Err(StoreRuntimeError::Control(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        }))
    ));
    assert!(!called.get());
    assert!(matches!(
        bound.attach(),
        Err(RetainedStoreStartError::Runtime(
            StoreRuntimeError::Control(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            })
        ))
    ));
    drop(root);
    assert_eq!(drops.get(), 1);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn ignored_prework_cancellation_keeps_control_priority_and_denies_following_callbacks() {
    let factory = factory(1);
    let account = account(&factory);
    let signal = CountedCancellation::default();
    let mut invocation_root = TestInvocationRoot::new();
    let (ledger, start, keys) = binding_plans();
    let mut bound = TestOperation::bind(
        &mut invocation_root,
        OperationControl::default().with_cancellation(signal.clone()),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let physical_before = account.snapshot();
    let mut output = [0; 3];
    let result = bound.with_exclusive_execution::<_, StoreInvocationError>(|context| {
        let layout = context.bind_group([keys.other_dimension])?;
        context.run_action(layout, [1], 256, || {
            output[0] = 17;
            signal.token.cancel();
        })?;
        assert!(matches!(
            context.run_action(layout, [1], 1, || output[1] = 29),
            Err(StoreRuntimeError::Control(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            }))
        ));
        assert_eq!(context.work_counters(keys.other_dimension)?, (1, 1, 0));
        assert!(
            context
                .run_action(layout, [1], 1, || output[2] = 41)
                .is_err()
        );
        Ok(())
    });
    assert!(matches!(
        result,
        Err(StoreRuntimeError::Control(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        }))
    ));
    assert!(matches!(
        bound.attach(),
        Err(RetainedStoreStartError::Runtime(
            StoreRuntimeError::Control(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            })
        ))
    ));
    assert_eq!(output, [17, 0, 0]);
    assert_eq!(account.snapshot(), physical_before);
    drop(invocation_root);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn ordinary_prework_cannot_bind_or_spend_the_reserved_failure_pool() {
    let factory = factory(1);
    let account = account(&factory);
    let mut invocation_root = TestInvocationRoot::new();
    let (ledger, start, keys) = binding_plans();
    let mut bound = TestOperation::bind(
        &mut invocation_root,
        OperationControl::default(),
        ledger,
        &account,
        start,
    )
    .unwrap();
    let physical_before = account.snapshot();
    let callback = Cell::new(false);
    let result = bound.with_exclusive_execution::<_, StoreInvocationError>(|context| {
        let ordinary = context.bind_group([keys.other_dimension])?;
        assert_eq!(
            context.work_counters(keys.failure_terminal_dimension)?,
            (0, 0, 0)
        );
        assert!(matches!(
            context.bind_group([keys.failure_terminal_dimension]),
            Err(StoreRuntimeError::Ledger(
                LedgerCause::UnknownDimension { dimension }
            )) if dimension == keys.failure_terminal_dimension
        ));
        assert!(
            context
                .run_action(ordinary, [1], 1, || callback.set(true))
                .is_err()
        );
        assert_eq!(
            context.work_counters(keys.failure_terminal_dimension)?,
            (0, 0, 0)
        );
        assert_eq!(context.work_counters(keys.other_dimension)?, (0, 0, 0));
        assert_eq!(context.work_counters(keys.dimension)?, (0, 0, 0));
        Ok(())
    });
    assert!(result.is_err());
    assert!(bound.attach().is_err());
    assert!(!callback.get());
    assert_eq!(account.snapshot(), physical_before);
    drop(invocation_root);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

struct DropProbe {
    drops: Arc<AtomicUsize>,
}

impl Drop for DropProbe {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
#[expect(
    clippy::forget_non_drop,
    reason = "the adversarial client forgets the bound permission while its actual root stays alive"
)]
fn forgotten_bound_view_keeps_control_in_the_root_and_escaping_storage_charged() {
    let factory = factory(1);
    let account = account(&factory);
    let control_drops = Arc::new(AtomicUsize::new(0));
    let probe = DropProbe {
        drops: Arc::clone(&control_drops),
    };
    let control = OperationControl::default().with_progress_observer(
        move |_: ProgressEvent<TestProgress, TestUnit>| {
            std::hint::black_box(&probe);
            ProgressDecision::Continue
        },
    );
    let mut invocation_root = TestInvocationRoot::new();
    let (ledger, start, keys) = binding_plans();
    let mut bound =
        TestOperation::bind(&mut invocation_root, control, ledger, &account, start).unwrap();
    let physical_before = account.snapshot();
    let scratch = bound
        .with_exclusive_execution::<_, StoreInvocationError>(|context| {
            context.allocate_bytes(keys.phase, keys.dimension, 5)
        })
        .unwrap();
    let capacity = scratch.as_ref().capacity() as u64;
    let physical_live = account.snapshot();
    assert_eq!(
        physical_delta(physical_before, physical_live),
        (capacity, 1)
    );
    assert_eq!(control_drops.load(Ordering::SeqCst), 0);
    std::mem::forget(bound);
    assert_eq!(control_drops.load(Ordering::SeqCst), 0);
    assert_eq!(account.snapshot(), physical_live);
    drop(invocation_root);
    assert_eq!(control_drops.load(Ordering::SeqCst), 1);
    assert_eq!(account.snapshot(), physical_live);
    assert_eq!(scratch.as_ref().capacity() as u64, capacity);
    drop(scratch);
    let released = account.snapshot();
    assert_eq!(
        released.live_retained_bytes(),
        physical_before.live_retained_bytes()
    );
    assert_eq!(
        released.live_retained_allocations(),
        physical_before.live_retained_allocations()
    );
    assert_eq!(
        released.peak_retained_bytes(),
        physical_live.peak_retained_bytes()
    );
    assert_eq!(
        released.peak_retained_allocations(),
        physical_live.peak_retained_allocations()
    );
    assert_eq!(
        released.total_admitted_retained_bytes(),
        physical_live.total_admitted_retained_bytes()
    );
    assert_eq!(
        released.total_admitted_retained_allocations(),
        physical_live.total_admitted_retained_allocations()
    );
    assert!(!released.poisoned());
}
