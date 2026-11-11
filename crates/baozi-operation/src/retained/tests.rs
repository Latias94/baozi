use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc as StdArc, Barrier};
use std::thread;

struct PanickingDropProbe(&'static AtomicU64);

impl Drop for PanickingDropProbe {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
        std::panic::panic_any(vec![0_u8; 8]);
    }
}

struct PhysicalDropObservation {
    account: PhysicalStorageAccount,
    drop_count: &'static AtomicU64,
    observed_bytes: &'static AtomicU64,
    observed_allocations: &'static AtomicU64,
}

impl Drop for PhysicalDropObservation {
    fn drop(&mut self) {
        self.drop_count.fetch_add(1, Ordering::SeqCst);
        let physical = self.account.snapshot();
        self.observed_bytes
            .store(physical.live_retained_bytes(), Ordering::SeqCst);
        self.observed_allocations
            .store(physical.live_retained_allocations(), Ordering::SeqCst);
    }
}

fn account_factory(max_live_accounts: u64) -> PhysicalStorageAccountFactory {
    let limits = PhysicalStorageAccountFactoryLimits::new(u64::MAX, max_live_accounts).unwrap();
    PhysicalStorageAccountFactory::try_new(limits).unwrap()
}

fn account(
    factory: &PhysicalStorageAccountFactory,
    bytes: u64,
    allocations: u64,
) -> PhysicalStorageAccount {
    factory
        .try_create_account(PhysicalStorageAccountLimits::new(bytes, allocations).unwrap())
        .unwrap()
}

fn empty_plan() -> AdmissionCharge {
    AdmissionCharge::new(0, 0)
}

fn retain<T: Send + Sync + 'static>(
    account: &PhysicalStorageAccount,
    backing: AdmissionCharge,
    value: T,
) -> Result<SharedRetainedStorage<T>, RetainedAllocationError> {
    let bytes = SharedRetainedStorage::<T>::header_bytes()?
        .checked_add(backing.bytes)
        .ok_or(RetainedAllocationError::AccountingOverflow)?;
    let allocations = backing
        .allocations
        .checked_add(1)
        .ok_or(RetainedAllocationError::AccountingOverflow)?;
    let mut admission = account.try_admit_retained(
        AdmissionCharge::new(bytes, allocations),
        AdmittedRetainedShareWork { private: () },
    )?;
    RetainedStorageLease::from_admission(&mut admission).try_bind_shared(value)
}

fn share<T>(source: &SharedRetainedStorage<T>) -> SharedRetainedStorage<T> {
    SharedRetainedStorage::from_allocation(source.allocation().share_after_test_admission())
}

use super::allocation::{RetainedFinalOwnerInner, RetainedPayload};

mod accounting;
