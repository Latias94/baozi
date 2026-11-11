use super::*;
use crate::CapacityPlan;
use crate::ledger::{DimensionPolicy, Ledger, LedgerLimits, LedgerTestProbe};
use crate::retained::allocation::test_retained_final_owner_allocator_entries;
use crate::retained::{
    AccountPoisonEvidence, AdmittedRetainedShareWork, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Owner;
impl crate::OperationOwner for Owner {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Build,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Dimension {
    Bytes,
}

fn ledger() -> Ledger<Owner, Phase, Dimension> {
    Ledger::try_new(
        LedgerLimits::new(
            16_384,
            [(
                Dimension::Bytes,
                DimensionPolicy::reservable_bytes(0, 0, 0, 16_384),
            )],
        )
        .unwrap(),
        &[Phase::Build],
    )
    .unwrap()
}

#[test]
fn shared_typed_table_keeps_one_charge_and_one_backing_after_source_first_drop() {
    fn require_unwind_traits<T: std::panic::UnwindSafe + std::panic::RefUnwindSafe>() {}
    require_unwind_traits::<RetainedStorage<Vec<u8>>>();
    require_unwind_traits::<SharedRetainedStorage<Vec<u8>>>();
    let account = account(16_384, 8);
    let mut ledger = ledger();
    let (capacity, _) = byte_plan(127);
    let bytes = SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap()
        + capacity.envelope_delta_bytes().unwrap();
    let mut reservation = ledger
        .reserve(Phase::Build, Dimension::Bytes, bytes)
        .unwrap();
    let probe = ledger.test_shared_probe();
    let mut admission = account
        .try_admit_retained(
            AdmissionCharge::new(bytes, 2),
            AdmittedRetainedShareWork { private: () },
        )
        .unwrap();
    let lease = RetainedStorageLease::from_admission(&mut admission);
    let mut source = lease
        .try_bind_shared(try_bytes(capacity))
        .unwrap()
        .with_attribution(reservation.take_storage_owner());
    drop(reservation);
    source.prepare_retained_output().unwrap();
    let derived =
        SharedRetainedStorage::from_allocation(source.allocation().share_after_test_admission());
    assert!(std::ptr::eq(source.as_ref(), derived.as_ref()));
    assert_eq!(account.snapshot().live_retained_bytes(), bytes);
    assert_eq!(account.snapshot().live_retained_allocations(), 2);
    assert_eq!(probe.current_live_bytes(), bytes);
    assert_eq!(probe.active_reservations(), 1);
    ledger.finish_direct_output().unwrap();
    let (snapshot, cause) = ledger.take_terminal_snapshot(0);
    assert_eq!(cause, None);
    assert_eq!(snapshot.current_live_bytes(), 0);
    assert_eq!(snapshot.active_reservations(), 0);
    assert_eq!(snapshot.peak_live_bytes(), bytes);
    assert_eq!(
        snapshot
            .dimension(Dimension::Bytes)
            .unwrap()
            .current_live_bytes(),
        0
    );
    drop(ledger);
    assert!(!probe.is_available());
    drop(source);
    assert_eq!(derived.as_ref(), &vec![7; 127]);
    assert_eq!(account.snapshot().live_retained_bytes(), bytes);
    let unwind = std::thread::spawn(move || {
        let _derived = derived;
        panic!("ordinary host unwind after typed sharing");
    })
    .join();
    assert!(unwind.is_err());
    drop(unwind);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn empty_typed_table_charges_only_its_actual_shared_header() {
    let account = account(16_384, 8);
    let mut ledger = ledger();
    let bytes = SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap();
    let mut reservation = ledger
        .reserve(Phase::Build, Dimension::Bytes, bytes)
        .unwrap();
    let mut admission = account
        .try_admit_retained(
            AdmissionCharge::new(bytes, 1),
            AdmittedRetainedShareWork { private: () },
        )
        .unwrap();
    let mut storage = RetainedStorageLease::from_admission(&mut admission)
        .try_bind_shared(Vec::<u8>::new())
        .unwrap()
        .with_attribution(reservation.take_storage_owner());
    drop(reservation);
    storage.prepare_retained_output().unwrap();
    assert!(storage.as_ref().is_empty());
    assert_eq!(account.snapshot().live_retained_bytes(), bytes);
    assert_eq!(account.snapshot().live_retained_allocations(), 1);
    drop(storage);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!account.snapshot().poisoned());
    ledger.finish_direct_output().unwrap();
    let (snapshot, cause) = ledger.take_terminal_snapshot(0);
    assert_eq!(cause, None);
    assert_eq!(snapshot.current_live_bytes(), 0);
    assert_eq!(snapshot.active_reservations(), 0);
    assert_eq!(snapshot.peak_live_bytes(), bytes);
}

#[test]
fn shared_header_allocation_failure_drops_payload_before_refund_or_retains_poisoned_charge() {
    struct Payload {
        account: PhysicalStorageAccount,
        observed_bytes: Arc<AtomicU64>,
        panic_on_drop: bool,
    }
    impl Drop for Payload {
        fn drop(&mut self) {
            self.observed_bytes.store(
                self.account.snapshot().live_retained_bytes(),
                Ordering::Relaxed,
            );
            assert!(!self.panic_on_drop, "typed payload destructor failed");
        }
    }

    for panic_on_drop in [false, true] {
        let account = account(4096, 8);
        let bytes = SharedRetainedStorage::<Payload>::header_bytes().unwrap();
        let observed_bytes = Arc::new(AtomicU64::new(0));
        let payload = Payload {
            account: account.share_after_test_admission().unwrap(),
            observed_bytes: Arc::clone(&observed_bytes),
            panic_on_drop,
        };
        let mut admission = account
            .try_admit_retained(
                AdmissionCharge::new(bytes, 1),
                AdmittedRetainedShareWork { private: () },
            )
            .unwrap();
        let lease = RetainedStorageLease::from_admission(&mut admission);
        crate::retained::fail_next_final_owner_allocation();
        let result = lease.try_bind_shared(payload);
        let expected = if panic_on_drop {
            RetainedAllocationError::ConstructionInvariantUnverified
        } else {
            RetainedAllocationError::AllocationFailed
        };
        assert!(matches!(result, Err(cause) if cause == expected));
        assert_eq!(observed_bytes.load(Ordering::Relaxed), bytes);
        assert_eq!(account.snapshot().poisoned(), panic_on_drop);
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            if panic_on_drop { bytes } else { 0 }
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            u64::from(panic_on_drop)
        );
    }
}

fn account(bytes: u64, allocations: u64) -> PhysicalStorageAccount {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    factory
        .try_create_account(PhysicalStorageAccountLimits::new(bytes, allocations).unwrap())
        .unwrap()
}

fn byte_plan(capacity: usize) -> (CapacityPlan, AdmissionCharge) {
    let capacity = CapacityPlan::for_type::<u8>(0, 0, capacity).unwrap();
    let bytes = capacity.envelope_delta_bytes().unwrap();
    (capacity, AdmissionCharge::new(bytes, u64::from(bytes != 0)))
}

fn try_bytes(capacity: CapacityPlan) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity.allocator_additional())
        .unwrap();
    capacity.finish(bytes.len(), bytes.capacity()).unwrap();
    bytes.resize(capacity.desired_capacity(), 7);
    bytes
}

struct ObserveDrop<'a> {
    bytes: Vec<u8>,
    account: &'a PhysicalStorageAccount,
    observed_bytes: &'a AtomicU64,
    drop_count: &'a AtomicU64,
    panic_on_drop: bool,
}

impl Drop for ObserveDrop<'_> {
    fn drop(&mut self) {
        assert!(!self.bytes.is_empty());
        self.observed_bytes.store(
            self.account.snapshot().live_retained_bytes(),
            Ordering::Relaxed,
        );
        self.drop_count.fetch_add(1, Ordering::Relaxed);
        assert!(!self.panic_on_drop, "retained storage destructor failure");
    }
}

#[test]
fn ordinary_drop_destroys_storage_before_releasing_its_charge() {
    let account = account(4_096, 8);
    let (capacity, plan) = byte_plan(127);
    let observed = AtomicU64::new(0);
    let drops = AtomicU64::new(0);
    let charge = plan;
    let mut admission = account
        .try_admit_retained(charge, AdmittedRetainedShareWork { private: () })
        .unwrap();
    let storage = RetainedStorageLease::from_admission(&mut admission).bind(ObserveDrop {
        bytes: try_bytes(capacity),
        account: &account,
        observed_bytes: &observed,
        drop_count: &drops,
        panic_on_drop: false,
    });

    assert!(storage.belongs_to(&account));
    assert_eq!(storage.as_ref().bytes.len(), 127);
    assert_eq!(storage.charged_bytes(), charge.bytes);
    assert_eq!(storage.charged_allocations(), 1);
    drop(storage);

    assert_eq!(drops.load(Ordering::Relaxed), 1);
    assert_eq!(observed.load(Ordering::Relaxed), charge.bytes);
    let released = account.snapshot();
    assert_eq!(released.live_retained_bytes(), 0);
    assert_eq!(released.live_retained_allocations(), 0);
    assert!(!released.poisoned());
}

#[test]
fn healthy_storage_uses_the_same_release_path_during_host_unwind() {
    let account = account(4_096, 8);
    let (capacity, plan) = byte_plan(255);
    let observed = AtomicU64::new(0);
    let drops = AtomicU64::new(0);
    let charge = plan;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut admission = account
            .try_admit_retained(charge, AdmittedRetainedShareWork { private: () })
            .unwrap();
        let _storage = RetainedStorageLease::from_admission(&mut admission).bind(ObserveDrop {
            bytes: try_bytes(capacity),
            account: &account,
            observed_bytes: &observed,
            drop_count: &drops,
            panic_on_drop: false,
        });
        panic!("unrelated host unwind");
    }));
    assert!(result.is_err());
    drop(result);

    assert_eq!(drops.load(Ordering::Relaxed), 1);
    assert_eq!(observed.load(Ordering::Relaxed), charge.bytes);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn explicit_cleanup_reports_storage_failure_and_keeps_its_charge() {
    let account = account(4_096, 8);
    let (capacity, plan) = byte_plan(63);
    let observed = AtomicU64::new(0);
    let drops = AtomicU64::new(0);
    let charge = plan;
    let mut admission = account
        .try_admit_retained(charge, AdmittedRetainedShareWork { private: () })
        .unwrap();
    let storage = RetainedStorageLease::from_admission(&mut admission).bind(ObserveDrop {
        bytes: try_bytes(capacity),
        account: &account,
        observed_bytes: &observed,
        drop_count: &drops,
        panic_on_drop: true,
    });

    assert!(matches!(
        storage.release_before_attribution(),
        FinalOwnerReleaseOutcome::StorageReleaseUnverified
    ));
    assert_eq!(drops.load(Ordering::Relaxed), 1);
    assert_eq!(observed.load(Ordering::Relaxed), charge.bytes);
    let retained = account.snapshot();
    assert_eq!(retained.live_retained_bytes(), charge.bytes);
    assert_eq!(retained.live_retained_allocations(), 1);
    assert!(retained.poisoned());
    assert_eq!(
        retained
            .first_poison_evidence()
            .map(AccountPoisonEvidence::reason),
        Some(AccountPoisonReason::RetainedStorageReleaseUnverified)
    );
}

#[test]
fn move_and_cleanup_do_not_allocate_a_shared_final_owner() {
    let account = account(4_096, 8);
    let mut ledger = ledger();
    let (capacity, plan) = byte_plan(511);
    let charge = plan;
    let mut reservation = ledger
        .reserve(Phase::Build, Dimension::Bytes, charge.bytes)
        .unwrap();
    let probe = ledger.test_shared_probe();
    let mut admission = account
        .try_admit_retained(charge, AdmittedRetainedShareWork { private: () })
        .unwrap();
    let allocator_entries = test_retained_final_owner_allocator_entries();
    let storage = RetainedStorageLease::from_admission(&mut admission)
        .bind(try_bytes(capacity))
        .with_attribution(reservation.take_storage_owner());
    drop(reservation);
    drop(ledger);
    assert!(probe.is_available());
    let original_pointer = storage.as_ref().as_ptr();
    let moved = storage;

    assert_eq!(moved.as_ref().as_ptr(), original_pointer);
    assert_eq!(
        test_retained_final_owner_allocator_entries(),
        allocator_entries
    );
    assert!(matches!(
        moved.release_before_attribution(),
        FinalOwnerReleaseOutcome::Clean
    ));
    assert_eq!(
        test_retained_final_owner_allocator_entries(),
        allocator_entries
    );
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!probe.is_available());
}

#[test]
fn attributed_inline_drop_preserves_payload_order_rollback_and_poison_containment() {
    struct AttributedDrop<'a> {
        _value: ObserveDrop<'a>,
        ledger: &'a LedgerTestProbe<Phase, Dimension>,
        observed: &'a AtomicU64,
    }

    impl Drop for AttributedDrop<'_> {
        fn drop(&mut self) {
            self.observed
                .store(self.ledger.current_live_bytes(), Ordering::Relaxed);
        }
    }

    for panic_on_drop in [false, true] {
        let account = account(4_096, 8);
        let mut ledger = ledger();
        let (capacity, plan) = byte_plan(63);
        let charge = plan;
        let mut reservation = ledger
            .reserve(Phase::Build, Dimension::Bytes, charge.bytes)
            .unwrap();
        let probe = ledger.test_shared_probe();
        let observed_physical = AtomicU64::new(0);
        let observed_attribution = AtomicU64::new(0);
        let drops = AtomicU64::new(0);
        let mut admission = account
            .try_admit_retained(charge, AdmittedRetainedShareWork { private: () })
            .unwrap();
        let mut storage = RetainedStorageLease::from_admission(&mut admission)
            .bind(AttributedDrop {
                _value: ObserveDrop {
                    bytes: try_bytes(capacity),
                    account: &account,
                    observed_bytes: &observed_physical,
                    drop_count: &drops,
                    panic_on_drop,
                },
                ledger: &probe,
                observed: &observed_attribution,
            })
            .with_attribution(reservation.take_storage_owner());
        drop(reservation);
        storage.prepare_retained_output().unwrap();

        drop(storage);

        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(observed_physical.load(Ordering::Relaxed), charge.bytes);
        assert_eq!(observed_attribution.load(Ordering::Relaxed), charge.bytes);
        let snapshot = ledger.try_snapshot().unwrap();
        let expected_bytes = if panic_on_drop { charge.bytes } else { 0 };
        assert_eq!(snapshot.current_live_bytes(), expected_bytes);
        assert_eq!(snapshot.active_reservations(), u64::from(panic_on_drop));
        assert_eq!(account.snapshot().live_retained_bytes(), expected_bytes);
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            u64::from(panic_on_drop)
        );
        assert_eq!(account.snapshot().poisoned(), panic_on_drop);
    }
}
