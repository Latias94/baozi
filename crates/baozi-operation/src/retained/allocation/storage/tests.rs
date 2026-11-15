use super::*;
use crate::ledger::{DimensionPolicy, Ledger, LedgerLimits, LedgerTestProbe};
use crate::retained::allocation::test_retained_final_owner_allocator_entries;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

struct Owner;
impl crate::OperationOwner for Owner {}

fn ledger() -> Ledger<Owner, u8> {
    Ledger::try_new(
        LedgerLimits::new(
            16_384,
            [(0_u8, DimensionPolicy::reservable_bytes(0, 0, 16_384))].into_iter(),
        )
        .unwrap(),
    )
    .unwrap()
}

fn retain<T>(ledger: &mut Ledger<Owner, u8>, value: T, backing: u64) -> SharedRetainedStorage<T> {
    let bytes = SharedRetainedStorage::<T>::header_bytes().unwrap() + backing;
    let mut reservation = ledger.reserve(0, bytes).unwrap();
    reservation.retain_for_output().unwrap();
    SharedRetainedStorage::try_new(value, reservation.take_storage_owner()).unwrap()
}

#[test]
fn shared_backing_keeps_its_original_attribution_in_both_drop_orders() {
    fn require_unwind_traits<T: std::panic::UnwindSafe + std::panic::RefUnwindSafe>() {}
    require_unwind_traits::<RetainedStorage<Vec<u8>>>();
    require_unwind_traits::<SharedRetainedStorage<Vec<u8>>>();
    for source_first in [false, true] {
        let mut ledger = ledger();
        let payload = vec![7_u8; 128];
        let pointer = payload.as_ptr();
        let backing = payload.capacity() as u64;
        let source = retain(&mut ledger, payload, backing);
        let probe = ledger.test_shared_probe();
        let bytes = SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap() + backing;
        let derived = source.share();
        assert!(std::ptr::eq(source.as_ref(), derived.as_ref()));
        assert_eq!(source.allocation.share_call_count(), 1);
        assert_eq!(probe.current_live_bytes(), bytes);
        assert_eq!(probe.active_reservations(), 1);
        let remaining = if source_first {
            drop(source);
            derived
        } else {
            drop(derived);
            source
        };
        assert_eq!(probe.current_live_bytes(), bytes);
        assert_eq!(remaining.as_ref().as_ptr(), pointer);
        drop(remaining);
        assert_eq!(probe.current_live_bytes(), 0);
        assert_eq!(probe.active_reservations(), 0);
        ledger.finish_direct_output().unwrap();
    }
}

#[test]
fn completed_shared_output_keeps_no_strong_ledger_edge() {
    let mut ledger = ledger();
    let source = retain(&mut ledger, vec![7_u8; 128], 128);
    let derived = source.share();
    let probe = ledger.test_shared_probe();
    ledger.finish_direct_output().unwrap();
    let (usage, cause) = ledger.take_terminal_resource_usage(0, 0, 0).unwrap();
    assert_eq!(cause, None);
    assert_eq!(
        usage.peak_live_bytes(),
        SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap() + 128
    );
    drop(ledger);
    assert!(!probe.is_available());
    drop(source);
    assert_eq!(derived.as_ref(), &[7; 128]);
    assert!(
        std::thread::spawn(move || {
            let _derived = derived;
            panic!("ordinary host unwind after shared output");
        })
        .join()
        .is_err()
    );
    assert!(!probe.is_available());
}

#[test]
fn empty_shared_table_charges_its_actual_header() {
    let mut ledger = ledger();
    let storage = retain(&mut ledger, Vec::<u8>::new(), 0);
    let probe = ledger.test_shared_probe();
    assert!(storage.as_ref().is_empty());
    assert_eq!(
        probe.current_live_bytes(),
        SharedRetainedStorage::<Vec<u8>>::header_bytes().unwrap()
    );
    drop(storage);
    assert_eq!(probe.current_live_bytes(), 0);
}

struct ObserveDrop {
    probe: LedgerTestProbe<u8>,
    observed: Arc<AtomicU64>,
    drops: Arc<AtomicU64>,
}
impl Drop for ObserveDrop {
    fn drop(&mut self) {
        self.observed
            .store(self.probe.current_live_bytes(), Ordering::SeqCst);
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn replacing_a_child_preserves_parent_backing_and_both_original_attributions() {
    let mut source = ledger();
    let mut edit = ledger();
    let bytes = SharedRetainedStorage::<ObserveDrop>::header_bytes().unwrap();
    let mut previous_reservation = source.reserve(0, bytes).unwrap();
    let mut replacement_reservation = edit.reserve(0, bytes).unwrap();
    previous_reservation.retain_for_output().unwrap();
    replacement_reservation.retain_for_output().unwrap();
    let source_probe = source.test_shared_probe();
    let edit_probe = edit.test_shared_probe();
    let source_observed = Arc::new(AtomicU64::new(0));
    let source_drops = Arc::new(AtomicU64::new(0));
    let edit_observed = Arc::new(AtomicU64::new(0));
    let edit_drops = Arc::new(AtomicU64::new(0));
    let previous_probe = source.test_shared_probe();
    let previous = SharedRetainedStorage::try_new(
        ObserveDrop {
            probe: previous_probe,
            observed: source_observed.clone(),
            drops: source_drops.clone(),
        },
        previous_reservation.take_storage_owner(),
    )
    .unwrap();
    let children = vec![previous];
    let parent_bytes =
        (children.capacity() * size_of::<SharedRetainedStorage<ObserveDrop>>()) as u64;
    let mut reservation = source.reserve(0, parent_bytes).unwrap();
    reservation.retain_for_output().unwrap();
    let mut parent = RetainedStorage::new(children, Some(reservation.take_storage_owner()));
    let backing = parent.as_ref().as_ptr();
    let capacity = parent.as_ref().capacity();
    let replacement_probe = edit.test_shared_probe();
    let replacement = SharedRetainedStorage::try_new(
        ObserveDrop {
            probe: replacement_probe,
            observed: edit_observed.clone(),
            drops: edit_drops.clone(),
        },
        replacement_reservation.take_storage_owner(),
    )
    .unwrap();
    let source_live = source_probe.current_live_bytes();
    let edit_live = edit_probe.current_live_bytes();
    let retired = parent.replace_member(0, replacement);
    assert_eq!(parent.as_ref().as_ptr(), backing);
    assert_eq!(parent.as_ref().capacity(), capacity);
    assert_eq!(source_probe.current_live_bytes(), source_live);
    assert_eq!(edit_probe.current_live_bytes(), edit_live);
    assert_eq!(source_drops.load(Ordering::SeqCst), 0);
    assert_eq!(edit_drops.load(Ordering::SeqCst), 0);
    drop(retired);
    assert_eq!(source_drops.load(Ordering::SeqCst), 1);
    assert_eq!(source_observed.load(Ordering::SeqCst), source_live);
    assert_eq!(source_probe.current_live_bytes(), parent_bytes);
    assert_eq!(edit_probe.current_live_bytes(), edit_live);
    drop(parent);
    assert_eq!(edit_drops.load(Ordering::SeqCst), 1);
    assert_eq!(edit_observed.load(Ordering::SeqCst), edit_live);
    assert_eq!(source_probe.current_live_bytes(), 0);
    assert_eq!(edit_probe.current_live_bytes(), 0);
    drop(source);
    drop(edit);
}

#[test]
fn failed_shared_header_destroys_payload_before_refunding_attribution() {
    let mut ledger = ledger();
    let bytes = SharedRetainedStorage::<ObserveDrop>::header_bytes().unwrap();
    let mut reservation = ledger.reserve(0, bytes).unwrap();
    reservation.retain_for_output().unwrap();
    let probe = ledger.test_shared_probe();
    let observed = Arc::new(AtomicU64::new(0));
    let drops = Arc::new(AtomicU64::new(0));
    let payload = ObserveDrop {
        probe: ledger.test_shared_probe(),
        observed: observed.clone(),
        drops: drops.clone(),
    };
    crate::retained::fail_next_final_owner_allocation();
    let result = SharedRetainedStorage::try_new(payload, reservation.take_storage_owner());
    assert!(matches!(
        result,
        Err(RetainedAllocationError::AllocationFailed)
    ));
    assert_eq!(observed.load(Ordering::SeqCst), bytes);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(probe.current_live_bytes(), 0);
    assert_eq!(probe.active_reservations(), 0);
}

#[test]
fn inline_payload_precedes_refund_during_normal_and_unwind_cleanup_without_a_shared_header() {
    for unwind in [false, true] {
        let mut ledger = ledger();
        let mut reservation = ledger.reserve(0, 7).unwrap();
        let probe = ledger.test_shared_probe();
        let observed = Arc::new(AtomicU64::new(0));
        let drops = Arc::new(AtomicU64::new(0));
        let entries = test_retained_final_owner_allocator_entries();
        let storage = RetainedStorage::new(
            ObserveDrop {
                probe: ledger.test_shared_probe(),
                observed: observed.clone(),
                drops: drops.clone(),
            },
            Some(reservation.take_storage_owner()),
        );
        drop(reservation);
        drop(ledger);
        assert!(probe.is_available());
        let result = catch_unwind(AssertUnwindSafe(move || {
            let _storage = storage;
            if unwind {
                panic!("ordinary host unwind");
            }
        }));
        assert_eq!(result.is_err(), unwind);
        assert_eq!(observed.load(Ordering::SeqCst), 7);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert!(!probe.is_available());
        assert_eq!(test_retained_final_owner_allocator_entries(), entries);
    }
}

#[test]
fn concurrent_shared_drops_select_exactly_one_payload_destruction_and_refund() {
    let mut ledger = ledger();
    // Issue a real reservation before observing its shared ledger.
    let bytes = SharedRetainedStorage::<ObserveDrop>::header_bytes().unwrap();
    let mut reservation = ledger.reserve(0, bytes).unwrap();
    reservation.retain_for_output().unwrap();
    let probe = ledger.test_shared_probe();
    let observed = Arc::new(AtomicU64::new(0));
    let drops = Arc::new(AtomicU64::new(0));
    let source = SharedRetainedStorage::try_new(
        ObserveDrop {
            probe: ledger.test_shared_probe(),
            observed: observed.clone(),
            drops: drops.clone(),
        },
        reservation.take_storage_owner(),
    )
    .unwrap();
    let start = Arc::new(Barrier::new(4));
    let owners = [source.share(), source.share(), source];
    let threads: Vec<_> = owners
        .into_iter()
        .map(|owner| {
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                drop(owner);
            })
        })
        .collect();
    start.wait();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(observed.load(Ordering::SeqCst), bytes);
    assert_eq!(probe.current_live_bytes(), 0);
    assert_eq!(probe.active_reservations(), 0);
}

#[test]
fn payload_drop_barrier_keeps_budget_unavailable_until_cleanup_finishes() {
    struct BlockingDrop {
        entered: Arc<Barrier>,
        release: Arc<Barrier>,
    }
    impl Drop for BlockingDrop {
        fn drop(&mut self) {
            self.entered.wait();
            self.release.wait();
        }
    }
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let bytes = SharedRetainedStorage::<BlockingDrop>::header_bytes().unwrap();
    let mut ledger = Ledger::<Owner, u8>::try_new(
        LedgerLimits::new(
            bytes,
            [(0_u8, DimensionPolicy::reservable_bytes(0, 0, bytes))].into_iter(),
        )
        .unwrap(),
    )
    .unwrap();
    let retained = retain(
        &mut ledger,
        BlockingDrop {
            entered: entered.clone(),
            release: release.clone(),
        },
        0,
    );
    let probe = ledger.test_shared_probe();
    let thread = std::thread::spawn(move || drop(retained));
    entered.wait();
    assert_eq!(probe.current_live_bytes(), bytes);
    let refused = ledger.reserve(0, 1);
    release.wait();
    thread.join().unwrap();
    assert!(matches!(
        refused,
        Err(crate::LedgerCause::LimitExceeded {
            class: crate::CounterClass::Live,
            ..
        })
    ));
    assert_eq!(probe.current_live_bytes(), 0);
    drop(
        ledger
            .reserve(0, bytes)
            .expect("budget returns after actual payload cleanup"),
    );
}

#[test]
fn inline_ceiling_covers_the_complete_extracted_shared_owner() {
    assert!(
        matches!(SharedRetainedStorage::<[u8; MAX_RETAINED_INLINE_BYTES]>::header_bytes(),
        Err(RetainedAllocationError::InlinePayloadTooLarge { bytes, limit: MAX_RETAINED_INLINE_BYTES })
            if bytes > MAX_RETAINED_INLINE_BYTES)
    );
}
