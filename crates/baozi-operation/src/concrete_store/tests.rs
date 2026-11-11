use super::*;

use crate::{
    DimensionPolicy, LedgerLimits, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits,
};
use std::num::{NonZeroU32, NonZeroU64};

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

pub(super) type TestOperation = DirectStoreOperation<TestOwner, TestProgress, TestUnit>;

#[derive(Clone, Copy)]
pub(super) struct TestKeys {
    pub(super) phase: StorePhaseKey,
    pub(super) snapshot_phase: StorePhaseKey,
    pub(super) unregistered_phase: StorePhaseKey,
    pub(super) dimension: StoreDimensionKey,
    pub(super) retained_dimension: StoreDimensionKey,
    pub(super) work_dimension: StoreDimensionKey,
    pub(super) share_dimension: StoreDimensionKey,
    pub(super) unregistered_dimension: StoreDimensionKey,
}

const fn test_catalog() -> StoreSemanticCatalogId {
    StoreSemanticCatalogId::new(*b"baozi-unit-store", NonZeroU32::MIN)
}

fn test_phase_semantic(local: u64) -> StorePhaseSemanticId {
    StorePhaseSemanticId::new(test_catalog(), NonZeroU64::new(local).unwrap())
}

fn test_dimension_semantic(local: u64) -> StoreDimensionSemanticId {
    StoreDimensionSemanticId::new(test_catalog(), NonZeroU64::new(local).unwrap())
}

pub(super) fn test_vocabulary() -> (StoreKeyDomain, TestKeys) {
    let domain = StoreKeyDomain::try_new(test_catalog()).unwrap();
    let phase = |local| domain.try_admit_phase(test_phase_semantic(local)).unwrap();
    let dimension = |local| {
        domain
            .try_admit_dimension(test_dimension_semantic(local))
            .unwrap()
    };
    let keys = TestKeys {
        phase: phase(1),
        snapshot_phase: phase(2),
        unregistered_phase: phase(3),
        dimension: dimension(1),
        retained_dimension: dimension(2),
        work_dimension: dimension(3),
        share_dimension: dimension(4),
        unregistered_dimension: dimension(5),
    };
    (domain, keys)
}

pub(super) fn direct_limits(keys: TestKeys, work_limit: u64) -> LedgerLimits<StoreDimensionKey> {
    LedgerLimits::new(
        u64::MAX,
        [
            (
                keys.dimension,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX, u64::MAX),
            ),
            (
                keys.retained_dimension,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX, u64::MAX),
            ),
            (
                keys.work_dimension,
                DimensionPolicy::counter(work_limit, work_limit, 0),
            ),
            (
                keys.share_dimension,
                DimensionPolicy::counter(u64::MAX, u64::MAX, 0),
            ),
        ],
    )
    .unwrap()
}

pub(super) fn execution_policy(
    keys: TestKeys,
) -> StoreExecutionPolicy<StorePhaseKey, StoreDimensionKey> {
    StoreExecutionPolicy {
        phase: keys.phase,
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
    let (_domain, keys) = test_vocabulary();
    let operation = TestOperation::try_new(
        control,
        direct_limits(keys, work_limit),
        &[keys.phase, keys.snapshot_phase],
        account,
        RetainedStoreSharePlan::new(keys.share_dimension, keys.share_dimension),
        execution_policy(keys),
        keys.snapshot_phase,
    )
    .unwrap();
    (operation, keys)
}

pub(super) fn test_final_progress() -> FinalProgress<TestProgress, TestUnit> {
    FinalProgress::new(TestProgress::Build, TestUnit::Items, 3)
}

#[test]
fn key_domains_resolve_only_their_own_runtime_keys() {
    let (domain, keys) = test_vocabulary();
    let (foreign, foreign_keys) = test_vocabulary();
    assert_eq!(domain.catalog(), test_catalog());
    assert_ne!(keys.phase, foreign_keys.phase);
    assert_ne!(keys.dimension, foreign_keys.dimension);
    assert_eq!(
        domain.resolve_phase(keys.phase),
        Some(test_phase_semantic(1))
    );
    assert_eq!(
        domain.resolve_dimension(keys.dimension),
        Some(test_dimension_semantic(1))
    );
    assert_eq!(domain.resolve_phase(foreign_keys.phase), None);
    assert_eq!(domain.resolve_dimension(foreign_keys.dimension), None);
    assert_eq!(foreign.resolve_phase(keys.phase), None);
    assert_eq!(foreign.resolve_dimension(keys.dimension), None);
}

#[test]
fn key_admission_rejects_a_different_catalog_or_revision() {
    let (domain, _) = test_vocabulary();
    for catalog in [
        StoreSemanticCatalogId::new(*b"other-unit-store", NonZeroU32::MIN),
        StoreSemanticCatalogId::new(*b"baozi-unit-store", NonZeroU32::new(2).unwrap()),
    ] {
        assert_eq!(
            domain.try_admit_phase(StorePhaseSemanticId::new(catalog, NonZeroU64::MIN)),
            None
        );
        assert_eq!(
            domain.try_admit_dimension(StoreDimensionSemanticId::new(catalog, NonZeroU64::MIN)),
            None
        );
    }
}

#[test]
fn semantic_encoding_preserves_kind_catalog_revision_and_local_identity() {
    let catalog = test_catalog().to_canonical_bytes();
    assert_eq!(&catalog[..16], b"baozi-unit-store");
    assert_eq!(&catalog[16..], &1_u32.to_be_bytes());
    let phase = test_phase_semantic(7).to_canonical_bytes();
    let dimension = test_dimension_semantic(7).to_canonical_bytes();
    assert_eq!(phase[0], 1);
    assert_eq!(dimension[0], 2);
    assert_eq!(&phase[1..21], &catalog);
    assert_eq!(&dimension[1..21], &catalog);
    assert_eq!(&phase[21..], &7_u64.to_be_bytes());
    assert_eq!(&dimension[21..], &7_u64.to_be_bytes());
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
            .with_exclusive_execution::<_, StoreInvocationError>(|context| {
                let layout = context.bind_group([keys.work_dimension])?;
                assert_eq!(context.run_action(layout, [2], 1, || 17)?, 17);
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
