use super::*;
use crate::CapacityPlan;
use crate::ledger::{DimensionPolicy, Ledger, LedgerLimits, LedgerTestProbe};
use crate::retained::allocation::test_retained_final_owner_allocator_entries;
use crate::retained::{
    PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Owner;
impl crate::OperationOwner for Owner {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Dimension {
    Bytes,
}

fn ledger() -> Ledger<Owner, Dimension> {
    Ledger::try_new(
        LedgerLimits::new(
            16_384,
            [(
                Dimension::Bytes,
                DimensionPolicy::reservable_bytes(0, 0, 16_384),
            )]
            .into_iter(),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn shared_typed_table_keeps_one_charge_and_one_backing_in_both_drop_orders() {
    fn require_unwind_traits<T: std::panic::UnwindSafe + std::panic::RefUnwindSafe>() {}
    require_unwind_traits::<RetainedStorage<Vec<u8>>>();
    require_unwind_traits::<SharedRetainedStorage<Vec<u8>>>();
    for source_first in [false, true] {
        let account = account(16_384, 8);
        let mut ledger = ledger();
        let (capacity, _) = byte_plan(127);
        let bytes = SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap()
            + capacity.envelope_delta_bytes().unwrap();
        let mut reservation = ledger.reserve(0, bytes).unwrap();
        let probe = ledger.test_shared_probe();
        let admission = account
            .try_admit_retained(AdmissionCharge::new(bytes, 2))
            .unwrap();
        let lease = RetainedStorageLease::from_admission(admission);
        let mut source = lease
            .try_bind_shared(try_bytes(capacity))
            .unwrap()
            .with_attribution(reservation.take_storage_owner());
        drop(reservation);
        source.prepare_retained_output().unwrap();
        let lineage = crate::retained::StoreOutputLineage::from_committed(
            account.share(),
            crate::retained::try_next_retained_set_id().unwrap(),
        );
        let shares = source.allocation().share_call_count();
        let derived = lineage
            .share_storage_with::<_, Dimension>(&account, &source)
            .unwrap();
        assert_eq!(source.allocation().share_call_count(), shares + 1);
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
        assert_eq!(snapshot.dimension(0).unwrap().current_live_bytes(), 0);
        drop(ledger);
        assert!(!probe.is_available());
        drop(lineage);
        let remaining = if source_first {
            drop(source);
            derived
        } else {
            drop(derived);
            source
        };
        assert_eq!(remaining.as_ref(), &vec![7; 127]);
        assert_eq!(account.snapshot().live_retained_bytes(), bytes);
        let unwind = std::thread::spawn(move || {
            let _remaining = remaining;
            panic!("ordinary host unwind after typed sharing");
        })
        .join();
        assert!(unwind.is_err());
        drop(unwind);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
    }
}

#[test]
fn empty_typed_table_charges_only_its_actual_shared_header() {
    let account = account(16_384, 8);
    let mut ledger = ledger();
    let bytes = SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap();
    let mut reservation = ledger.reserve(0, bytes).unwrap();
    let admission = account
        .try_admit_retained(AdmissionCharge::new(bytes, 1))
        .unwrap();
    let mut storage = RetainedStorageLease::from_admission(admission)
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
    ledger.finish_direct_output().unwrap();
    let (snapshot, cause) = ledger.take_terminal_snapshot(0);
    assert_eq!(cause, None);
    assert_eq!(snapshot.current_live_bytes(), 0);
    assert_eq!(snapshot.active_reservations(), 0);
    assert_eq!(snapshot.peak_live_bytes(), bytes);
}

#[test]
fn shared_header_allocation_failure_drops_payload_before_refund_or_counter_panic() {
    struct Payload {
        account: PhysicalStorageAccount,
        observed_bytes: Arc<AtomicU64>,
    }
    impl Drop for Payload {
        fn drop(&mut self) {
            self.observed_bytes.store(
                self.account.snapshot().live_retained_bytes(),
                Ordering::Relaxed,
            );
        }
    }

    for counter_release_failure in [false, true] {
        let account = account(4096, 8);
        let bytes = SharedRetainedStorage::<Payload>::header_bytes().unwrap();
        let observed_bytes = Arc::new(AtomicU64::new(0));
        let payload = Payload {
            account: account.share(),
            observed_bytes: Arc::clone(&observed_bytes),
        };
        let admission = account
            .try_admit_retained(AdmissionCharge::new(bytes, 1))
            .unwrap();
        let lease = RetainedStorageLease::from_admission(admission);
        if counter_release_failure {
            account.release_retained_charge(AdmissionCharge::new(0, 1));
        }
        crate::retained::fail_next_final_owner_allocation();
        let result = catch_unwind(AssertUnwindSafe(|| lease.try_bind_shared(payload)));
        if counter_release_failure {
            assert!(result.is_err());
            let counters = account
                .inner
                .value()
                .counters
                .lock()
                .unwrap_err()
                .into_inner();
            assert_eq!(counters.live_bytes, bytes);
            assert_eq!(counters.live_allocations, 0);
        } else {
            assert!(matches!(
                result.unwrap(),
                Err(RetainedAllocationError::AllocationFailed)
            ));
            assert_eq!(account.snapshot().live_retained_bytes(), 0);
            assert_eq!(account.snapshot().live_retained_allocations(), 0);
        }
        assert_eq!(observed_bytes.load(Ordering::Relaxed), bytes);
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
}

impl Drop for ObserveDrop<'_> {
    fn drop(&mut self) {
        assert!(!self.bytes.is_empty());
        self.observed_bytes.store(
            self.account.snapshot().live_retained_bytes(),
            Ordering::Relaxed,
        );
        self.drop_count.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn ordinary_drop_destroys_storage_before_releasing_its_charge() {
    let account = account(4_096, 8);
    let (capacity, plan) = byte_plan(127);
    let observed = AtomicU64::new(0);
    let drops = AtomicU64::new(0);
    let charge = plan;
    let admission = account.try_admit_retained(charge).unwrap();
    let storage = RetainedStorageLease::from_admission(admission).bind(ObserveDrop {
        bytes: try_bytes(capacity),
        account: &account,
        observed_bytes: &observed,
        drop_count: &drops,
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
}

#[test]
fn healthy_storage_uses_the_same_release_path_during_host_unwind() {
    let account = account(4_096, 8);
    let (capacity, plan) = byte_plan(255);
    let observed = AtomicU64::new(0);
    let drops = AtomicU64::new(0);
    let charge = plan;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let admission = account.try_admit_retained(charge).unwrap();
        let _storage = RetainedStorageLease::from_admission(admission).bind(ObserveDrop {
            bytes: try_bytes(capacity),
            account: &account,
            observed_bytes: &observed,
            drop_count: &drops,
        });
        panic!("unrelated host unwind");
    }));
    assert!(result.is_err());
    drop(result);

    assert_eq!(drops.load(Ordering::Relaxed), 1);
    assert_eq!(observed.load(Ordering::Relaxed), charge.bytes);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn explicit_cleanup_panics_on_counter_underflow_after_storage_drop_without_retry() {
    let account = account(4_096, 8);
    let (capacity, plan) = byte_plan(63);
    let observed = AtomicU64::new(0);
    let drops = AtomicU64::new(0);
    let charge = plan;
    let admission = account.try_admit_retained(charge).unwrap();
    let storage = RetainedStorageLease::from_admission(admission).bind(ObserveDrop {
        bytes: try_bytes(capacity),
        account: &account,
        observed_bytes: &observed,
        drop_count: &drops,
    });
    // Force an allocation-counter underflow without refunding the live backing bytes.
    account.release_retained_charge(AdmissionCharge::new(0, charge.allocations));

    let result = catch_unwind(AssertUnwindSafe(|| storage.release_before_attribution()));
    assert!(result.is_err());
    assert_eq!(drops.load(Ordering::Relaxed), 1);
    assert_eq!(observed.load(Ordering::Relaxed), charge.bytes);
    let counters = account
        .inner
        .value()
        .counters
        .lock()
        .unwrap_err()
        .into_inner();
    assert_eq!(counters.live_bytes, charge.bytes);
    assert_eq!(counters.live_allocations, 0);
}

#[test]
fn move_and_cleanup_do_not_allocate_a_shared_final_owner() {
    let account = account(4_096, 8);
    let mut ledger = ledger();
    let (capacity, plan) = byte_plan(511);
    let charge = plan;
    let mut reservation = ledger.reserve(0, charge.bytes).unwrap();
    let probe = ledger.test_shared_probe();
    let admission = account.try_admit_retained(charge).unwrap();
    let allocator_entries = test_retained_final_owner_allocator_entries();
    let storage = RetainedStorageLease::from_admission(admission)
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
    moved.release_before_attribution();
    assert_eq!(
        test_retained_final_owner_allocator_entries(),
        allocator_entries
    );
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!probe.is_available());
}

#[test]
fn attributed_inline_drop_releases_payload_before_physical_and_logical_charges() {
    struct AttributedDrop<'a> {
        _value: ObserveDrop<'a>,
        ledger: &'a LedgerTestProbe<Dimension>,
        observed: &'a AtomicU64,
    }

    impl Drop for AttributedDrop<'_> {
        fn drop(&mut self) {
            self.observed
                .store(self.ledger.current_live_bytes(), Ordering::Relaxed);
        }
    }

    let account = account(4_096, 8);
    let mut ledger = ledger();
    let (capacity, plan) = byte_plan(63);
    let charge = plan;
    let mut reservation = ledger.reserve(0, charge.bytes).unwrap();
    let probe = ledger.test_shared_probe();
    let observed_physical = AtomicU64::new(0);
    let observed_attribution = AtomicU64::new(0);
    let drops = AtomicU64::new(0);
    let admission = account.try_admit_retained(charge).unwrap();
    let mut storage = RetainedStorageLease::from_admission(admission)
        .bind(AttributedDrop {
            _value: ObserveDrop {
                bytes: try_bytes(capacity),
                account: &account,
                observed_bytes: &observed_physical,
                drop_count: &drops,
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
    let probe = ledger.test_shared_probe();
    assert_eq!(probe.current_live_bytes(), 0);
    assert_eq!(probe.active_reservations(), 0);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}
