use super::*;

use crate::{
    DimensionPolicy, LedgerLimits, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits,
};

mod admission;

pub(super) struct TestOwner;

impl OperationOwner for TestOwner {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TestProgress {
    Build,
}

impl ProgressPhase for TestProgress {
    fn order(self) -> u32 {
        0
    }

    fn stable_id(self) -> &'static str {
        "build"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TestUnit {
    Items,
}

impl ProgressUnit for TestUnit {
    fn stable_id(self) -> &'static str {
        "items"
    }
}

pub(super) fn test_factory() -> PhysicalStorageAccountFactory {
    PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).expect("test factory limits"),
    )
    .expect("test factory")
}

pub(super) fn test_account(factory: &PhysicalStorageAccountFactory) -> PhysicalStorageAccount {
    factory
        .try_create_account(
            PhysicalStorageAccountLimits::new(u64::MAX, 256).expect("test account limits"),
        )
        .expect("test account")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TestDimension {
    ScratchBytes,
    RetainedBytes,
    Work,
    ShareWork,
    Unregistered,
}

pub(super) type TestOperation =
    DirectStoreOperation<TestOwner, TestProgress, TestUnit, TestDimension>;

#[derive(Clone, Copy)]
pub(super) struct TestKeys {
    pub(super) dimension: usize,
    pub(super) retained_dimension: usize,
    pub(super) work_dimension: usize,
    pub(super) share_dimension: usize,
    pub(super) unregistered_dimension: usize,
}

pub(super) const fn test_keys() -> TestKeys {
    TestKeys {
        dimension: TestDimension::ScratchBytes as usize,
        retained_dimension: TestDimension::RetainedBytes as usize,
        work_dimension: TestDimension::Work as usize,
        share_dimension: TestDimension::ShareWork as usize,
        unregistered_dimension: TestDimension::Unregistered as usize,
    }
}

pub(super) fn direct_limits(work_limit: u64) -> LedgerLimits<TestDimension> {
    LedgerLimits::new(
        u64::MAX,
        [
            (
                TestDimension::ScratchBytes,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            ),
            (
                TestDimension::RetainedBytes,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            ),
            (
                TestDimension::Work,
                DimensionPolicy::counter(work_limit, work_limit),
            ),
            (
                TestDimension::ShareWork,
                DimensionPolicy::counter(u64::MAX, u64::MAX),
            ),
        ]
        .into_iter(),
    )
    .unwrap()
}

pub(super) fn execution_policy(keys: TestKeys) -> StoreExecutionPolicy {
    StoreExecutionPolicy {
        work_dimension: keys.work_dimension,
        scratch_dimension: keys.dimension,
        retained_dimension: keys.retained_dimension,
        semantic_bytes_dimension: None,
    }
}

pub(super) fn direct_operation(
    control: OperationControl<TestProgress, TestUnit>,
    account: PhysicalStorageAccount,
    work_limit: u64,
) -> (TestOperation, TestKeys) {
    let keys = test_keys();
    let operation = TestOperation::try_new(
        control,
        direct_limits(work_limit),
        account,
        RetainedStoreSharePlan::new(keys.share_dimension, keys.share_dimension),
        execution_policy(keys),
    )
    .unwrap();
    (operation, keys)
}

pub(super) fn test_final_progress() -> FinalProgress<TestProgress, TestUnit> {
    FinalProgress::new(TestProgress::Build, TestUnit::Items, 3)
}

#[test]
fn direct_operation_and_finished_snapshot_can_move_between_threads() {
    fn assert_send<T: Send>() {}
    assert_send::<TestOperation>();
    let factory = test_factory();
    let (mut operation, keys) =
        direct_operation(OperationControl::default(), test_account(&factory), 8);
    std::thread::spawn(move || {
        operation
            .with_exclusive_execution::<_, StoreInvocationError<TestDimension>>(|context| {
                let positions = [keys.work_dimension];
                assert_eq!(context.run_action(positions, [2], 1, || 17)?, 17);
                Ok(())
            })
            .unwrap();
        operation
            .finish_without_output(None, test_final_progress())
            .unwrap()
    })
    .join()
    .map(|finished| {
        assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
        assert!(finished.output.is_none());
        let work = finished
            .snapshot
            .as_ref()
            .dimension(keys.work_dimension)
            .unwrap();
        assert_eq!((work.attempted(), work.consumed()), (2, 2));
    })
    .unwrap();
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
