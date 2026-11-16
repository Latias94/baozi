use super::*;
use crate::ledger::{DimensionPolicy, Ledger, LedgerLimits, LedgerTestProbe};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};

struct Owner;
impl crate::OperationOwner for Owner {}

fn ledger(limit: u64) -> Ledger<Owner, u8> {
    Ledger::try_new(
        LedgerLimits::new(
            limit,
            [(0_u8, DimensionPolicy::reservable_bytes(0, 0, limit))].into_iter(),
        )
        .unwrap(),
    )
    .unwrap()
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
fn inline_payload_precedes_refund_during_normal_and_unwind_cleanup() {
    fn require_unwind_traits<T: std::panic::UnwindSafe + std::panic::RefUnwindSafe>() {}
    require_unwind_traits::<RetainedStorage<Vec<u8>>>();

    for unwind in [false, true] {
        let mut ledger = ledger(7);
        let mut reservation = ledger.reserve(0, 7).unwrap();
        let probe = ledger.test_shared_probe();
        let observed = Arc::new(AtomicU64::new(0));
        let drops = Arc::new(AtomicU64::new(0));
        let storage = RetainedStorage::new(
            ObserveDrop {
                probe: ledger.test_shared_probe(),
                observed: Arc::clone(&observed),
                drops: Arc::clone(&drops),
            },
            Some(reservation.take_storage_owner()),
        );
        drop(reservation);
        assert_eq!(probe.current_live_bytes(), 7);
        assert_eq!(probe.active_reservations(), 1);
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
    }
}

#[test]
fn classified_inline_output_keeps_only_a_weak_ledger_edge_before_and_after_completion() {
    for complete in [false, true] {
        let mut ledger = ledger(7);
        let mut reservation = ledger.reserve(0, 7).unwrap();
        reservation.retain_for_output().unwrap();
        let probe = ledger.test_shared_probe();
        let observed = Arc::new(AtomicU64::new(u64::MAX));
        let drops = Arc::new(AtomicU64::new(0));
        let storage = RetainedStorage::new(
            (
                vec![7_u8; 7],
                ObserveDrop {
                    probe: ledger.test_shared_probe(),
                    observed: Arc::clone(&observed),
                    drops: Arc::clone(&drops),
                },
            ),
            Some(reservation.take_storage_owner()),
        );
        drop(reservation);
        assert_eq!(probe.current_live_bytes(), 7);
        assert_eq!(probe.active_reservations(), 1);
        if complete {
            ledger.finish_direct_output().unwrap();
            let (usage, cause) = ledger.take_terminal_resource_usage(0, 0, 0).unwrap();
            assert_eq!(cause, None);
            assert_eq!(usage.peak_live_bytes(), 7);
            assert_eq!(probe.current_live_bytes(), 0);
            assert_eq!(probe.active_reservations(), 0);
        }
        drop(ledger);
        assert!(!probe.is_available());
        assert_eq!(storage.as_ref().0, [7; 7]);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert!(
            std::thread::spawn(move || {
                let _storage = storage;
                panic!("ordinary host unwind after ledger destruction");
            })
            .join()
            .is_err()
        );
        assert_eq!(observed.load(Ordering::SeqCst), 0);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert!(!probe.is_available());
    }
}

#[test]
fn payload_drop_barrier_keeps_inline_lease_budget_unavailable_until_cleanup_finishes() {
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
    let mut ledger = ledger(7);
    let mut reservation = ledger.reserve(0, 7).unwrap();
    let storage = RetainedStorage::new(
        BlockingDrop {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        },
        Some(reservation.take_storage_owner()),
    );
    drop(reservation);
    let probe = ledger.test_shared_probe();
    let thread = std::thread::spawn(move || drop(storage));
    entered.wait();
    let live = probe.current_live_bytes();
    let active = probe.active_reservations();
    let refused = ledger.reserve(0, 1);
    release.wait();
    thread.join().unwrap();
    assert_eq!(live, 7);
    assert_eq!(active, 1);
    assert!(matches!(
        refused,
        Err(crate::LedgerCause::LimitExceeded {
            class: crate::CounterClass::Live,
            value: 8,
            limit: 7,
            ..
        })
    ));
    assert_eq!(probe.current_live_bytes(), 0);
    assert_eq!(probe.active_reservations(), 0);
    drop(
        ledger
            .reserve(0, 7)
            .expect("cleanup returns the actual lease budget"),
    );
}

#[test]
fn panicking_payload_poisons_its_mutex_and_still_refunds_the_inline_lease() {
    struct PanicOnDrop {
        probe: LedgerTestProbe<u8>,
        observed: Arc<Mutex<u64>>,
    }
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            let mut observed = self.observed.lock().unwrap();
            *observed = self.probe.current_live_bytes();
            panic!("payload cleanup failed while holding its own mutex");
        }
    }

    let mut ledger = ledger(7);
    let mut reservation = ledger.reserve(0, 7).unwrap();
    let probe = ledger.test_shared_probe();
    let observed = Arc::new(Mutex::new(0));
    let storage = RetainedStorage::new(
        PanicOnDrop {
            probe: ledger.test_shared_probe(),
            observed: Arc::clone(&observed),
        },
        Some(reservation.take_storage_owner()),
    );
    drop(reservation);
    assert!(catch_unwind(AssertUnwindSafe(|| drop(storage))).is_err());
    assert!(observed.is_poisoned());
    assert_eq!(*observed.lock().unwrap_err().into_inner(), 7);
    assert_eq!(probe.current_live_bytes(), 0);
    assert_eq!(probe.active_reservations(), 0);
    ledger.finish_direct_output().unwrap();
    drop(ledger);
    assert!(!probe.is_available());
}
