use super::*;
use crate::ledger::{CounterClass, DimensionPolicy, LedgerCause, LedgerLimits};
use crate::retained::{
    AdmissionCharge, AdmittedRetainedShareWork, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits, RetainedStorageLease,
    SharedRetainedStorage,
};

struct Owner;
impl crate::OperationOwner for Owner {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Progress;
impl crate::ProgressPhase for Progress {
    fn order(self) -> u32 {
        0
    }
    fn stable_id(self) -> &'static str {
        "share"
    }
}
impl crate::ProgressUnit for Progress {
    fn stable_id(self) -> &'static str {
        "handles"
    }
}
type Invocation = crate::retained::DirectOperation<Owner, Progress, Progress, u8>;

fn invocation(attempted: u64, consumed: u64) -> Invocation {
    let (account, storage) = source();
    drop(storage);
    Invocation::try_new(
        crate::OperationControl::default(),
        LedgerLimits::new(
            16_384,
            [(1, DimensionPolicy::counter(attempted, consumed))].into_iter(),
        )
        .unwrap(),
        account,
        RetainedHandleSharePlan::new(0, 0),
    )
    .unwrap()
}

fn admit(
    owner: &mut Invocation,
) -> Result<BorrowedRetainedShareWork<'_, u8>, RetainedWriterError<u8>> {
    let mut work = owner
        .exclusive_parts()
        .map_err(|cause| match cause {
            crate::retained::ExecutionError::Ledger(cause) => RetainedWriterError::Ledger(cause),
            _ => panic!("share fixture stopped before admission"),
        })?
        .work;
    let frame = work
        .work
        .admit_observed([0, 0], [1, 1], WorkLane::Internal)
        .map_err(RetainedWriterError::Ledger)?;
    Ok(BorrowedRetainedShareWork {
        work,
        frame,
        amounts: [1, 1],
    })
}

fn source() -> (PhysicalStorageAccount, SharedRetainedStorage<u64>) {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let account = factory
        .try_create_account(PhysicalStorageAccountLimits::new(16_384, 8).unwrap())
        .unwrap();
    let source = {
        let mut admission = account
            .try_admit_retained(
                AdmissionCharge::new(SharedRetainedStorage::<u64>::header_bytes().unwrap(), 1),
                AdmittedRetainedShareWork { private: () },
            )
            .unwrap();
        RetainedStorageLease::from_admission(&mut admission)
            .try_bind_shared(37)
            .unwrap()
    };
    (account, source)
}

#[test]
fn borrowed_share_uses_one_backing_and_resolves_both_duplicate_row_prefixes() {
    let mut owner = invocation(2, 2);
    let (account, source) = source();
    let baseline = account.snapshot();
    let share = admit(&mut owner)
        .unwrap()
        .try_share_storage(&source)
        .unwrap_or_else(|_| panic!("admitted clone and handle complete"));
    let shared = share;
    assert!(std::ptr::eq(source.as_ref(), shared.as_ref()));
    let work = owner.dimension(0).unwrap();
    assert_eq!((work.attempted(), work.consumed()), (2, 2));
    owner
        .exclusive_parts()
        .unwrap()
        .work
        .check_quiescent()
        .unwrap();
    assert_eq!(
        account.snapshot().live_retained_bytes(),
        baseline.live_retained_bytes()
    );
    assert_eq!(
        account.snapshot().live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    drop(source);
    assert_eq!(*shared.as_ref(), 37);
    drop(shared);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn borrowed_share_denial_keeps_attempts_and_never_clones_or_reserves_a_suffix() {
    for (attempted, consumed, class) in [
        (1, 1, CounterClass::Attempted),
        (2, 1, CounterClass::Consumed),
    ] {
        let mut owner = invocation(attempted, consumed);
        let (account, source) = source();
        let baseline = account.snapshot();
        let result = admit(&mut owner);
        assert!(matches!(
            result,
            Err(RetainedWriterError::Ledger(LedgerCause::LimitExceeded {
                class: actual,
                dimension: 1,
                value: 2,
                limit: 1,
            })) if actual == class
        ));
        drop(result);
        let work = owner.dimension(0).unwrap();
        assert_eq!((work.attempted(), work.consumed()), (2, 0));
        owner
            .exclusive_parts()
            .unwrap()
            .work
            .check_quiescent()
            .unwrap();
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        drop(source);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert!(!account.snapshot().poisoned());
    }
}

#[test]
fn borrowed_share_abandonment_preserves_completed_work_and_latches_integrity() {
    for completed in [false, true] {
        let mut owner = invocation(2, 2);
        let mut work = admit(&mut owner).unwrap();
        if completed {
            work.complete_reference_clone().unwrap();
        }
        let counters = work.work.counters(0).unwrap();
        drop(work);
        assert!(owner.dimension(0).is_none());
        assert!(matches!(
            owner.exclusive_parts(),
            Err(crate::retained::ExecutionError::Ledger(
                LedgerCause::FinalSnapshotShapeMismatch
            ))
        ));
        let failure = owner.finish(
            None::<()>,
            None,
            crate::FinalProgress::new(Progress, Progress, 0),
            None::<fn() -> Result<(), u32>>,
        );
        assert!(failure.is_err());
        assert_eq!((counters.0, counters.1), (2, u64::from(completed)));
    }
}

#[test]
fn borrowed_share_explicit_partial_resolution_releases_only_the_unfinished_suffix() {
    for completed in [false, true] {
        let mut owner = invocation(2, 2);
        let mut work = admit(&mut owner).unwrap();
        if completed {
            work.complete_reference_clone().unwrap();
        }
        work.finish_partial().unwrap();
        let work = owner.dimension(0).unwrap();
        assert_eq!(
            (work.attempted(), work.consumed()),
            (2, u64::from(completed))
        );
        owner
            .exclusive_parts()
            .unwrap()
            .work
            .check_quiescent()
            .unwrap();
    }
}

#[test]
fn borrowed_share_clone_completion_failure_returns_its_owner_and_releases_only_the_suffix() {
    struct FailAfterClone<'op>(BorrowedRetainedShareWork<'op, u8>);

    impl AdmittedShareWork<u8> for FailAfterClone<'_> {
        fn complete_reference_clone(&mut self) -> Result<(), LedgerCause<u8>> {
            self.0.complete_reference_clone()?;
            Err(LedgerCause::FinalSnapshotShapeMismatch)
        }

        fn complete_typed_handle(self) -> Result<(), LedgerCause<u8>> {
            panic!("the failed clone checkpoint cannot construct a typed handle")
        }

        fn finish_partial(self) -> Result<(), LedgerCause<u8>> {
            self.0.finish_partial()
        }
    }

    let mut owner = invocation(2, 2);
    let (account, source) = source();
    let work = admit(&mut owner).unwrap();
    let Err(failure) =
        share_allocation_after_admitted_work(FailAfterClone(work), source.allocation())
    else {
        panic!("injected failure after the real reference clone")
    };
    let (shared, cause) = failure.into_parts();
    assert!(matches!(cause, LedgerCause::FinalSnapshotShapeMismatch));
    let work = owner.dimension(0).unwrap();
    assert_eq!((work.attempted(), work.consumed()), (2, 1));
    owner
        .exclusive_parts()
        .unwrap()
        .work
        .check_quiescent()
        .unwrap();
    drop(source);
    assert!(account.snapshot().live_retained_bytes() > 0);
    drop(shared);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}
