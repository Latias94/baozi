//! Allocation-bound physical leases; payloads are destroyed before their charge is refunded.

use super::PhysicalStorageAccount;
use super::account::{AccountPoisonReason, AccountPoisoned, AdmissionCharge, AdmissionError};
use super::final_owner::{
    FinalOwnerAllocation, FinalOwnerAllocationError, FinalOwnerInnerDrop,
    unreachable_final_owner_state,
};
#[cfg(test)]
use super::take_injected_final_owner_allocation_failure;
use crate::control::discard_untrusted_panic_payload;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use triomphe::UniqueArc;

mod storage;
pub(crate) use storage::RetainedStorageLease;
pub use storage::{RetainedStorage, SharedRetainedStorage};

#[cfg(test)]
std::thread_local! {
    static RETAINED_FINAL_OWNER_ALLOCATOR_ENTRIES: std::cell::Cell<usize> = const {
        std::cell::Cell::new(0)
    };
}

/// Bounds the inline ownership header moved out of the final shared allocation.
pub(crate) const MAX_RETAINED_INLINE_BYTES: usize = 4 * 1024;

pub(super) trait AdmissionOwner {
    fn release_admission(&self, charge: AdmissionCharge);
}

pub(super) struct AdmissionLease<O: AdmissionOwner> {
    pub(super) owner: O,
    charge: AdmissionCharge,
    armed: bool,
}

impl<O: AdmissionOwner> AdmissionLease<O> {
    pub(super) const fn new(owner: O, charge: AdmissionCharge) -> Self {
        Self {
            owner,
            charge,
            armed: true,
        }
    }
}

impl<O: AdmissionOwner> Drop for AdmissionLease<O> {
    fn drop(&mut self) {
        if self.armed {
            self.owner.release_admission(self.charge);
        }
    }
}

impl AdmissionLease<PhysicalStorageAccount> {
    fn release_retained_admission(&mut self) -> Result<(), AccountPoisoned> {
        let release = self.owner.release_retained_charge(self.charge);
        if release.is_ok() {
            self.armed = false;
        }
        release
    }
}

pub(super) struct RetainedLeaseGuard {
    pub(super) lease: Option<RetainedLease>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetainedLeaseReleaseOutcome {
    Clean,
    ChargeReleaseUnverified,
}

impl RetainedLeaseGuard {
    pub(super) const fn unarmed() -> Self {
        Self { lease: None }
    }

    fn arm(&mut self, lease: RetainedLease) {
        self.lease = Some(lease);
    }

    fn get(&self) -> &RetainedLease {
        match self.lease.as_ref() {
            Some(lease) => lease,
            None => unreachable_final_owner_state(),
        }
    }

    fn release_after_verified_storage_drop(&mut self) -> RetainedLeaseReleaseOutcome {
        let Some(mut lease) = self.lease.take() else {
            return RetainedLeaseReleaseOutcome::Clean;
        };
        match catch_unwind(AssertUnwindSafe(|| lease.release_retained_admission())) {
            Ok(Ok(())) => {
                drop(lease);
                RetainedLeaseReleaseOutcome::Clean
            }
            Ok(Err(_)) => {
                self.lease = Some(lease);
                RetainedLeaseReleaseOutcome::ChargeReleaseUnverified
            }
            Err(payload) => {
                let _ = lease
                    .owner
                    .record_poison(AccountPoisonReason::RetainedStorageReleaseUnverified);
                std::mem::forget(lease);
                discard_untrusted_panic_payload(payload);
                RetainedLeaseReleaseOutcome::ChargeReleaseUnverified
            }
        }
    }
}

impl Drop for RetainedLeaseGuard {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            std::mem::forget(lease);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FinalOwnerReleaseOutcome {
    Clean,
    StorageReleaseUnverified,
    ChargeReleaseUnverified,
}

pub(super) type RetainedLease = AdmissionLease<PhysicalStorageAccount>;

pub(super) struct RetainedFinalOwnerInner<T> {
    pub(super) value: Option<T>,
    lease: RetainedLeaseGuard,
    #[cfg(test)]
    share_calls: AtomicUsize,
}

impl<T> RetainedFinalOwnerInner<T> {
    const fn unarmed() -> Self {
        Self {
            value: None,
            lease: RetainedLeaseGuard::unarmed(),
            #[cfg(test)]
            share_calls: AtomicUsize::new(0),
        }
    }

    fn value(&self) -> &T {
        match self.value.as_ref() {
            Some(value) => value,
            None => unreachable_final_owner_state(),
        }
    }

    fn lease(&self) -> &RetainedLease {
        self.lease.get()
    }

    fn release_retained(&mut self) -> FinalOwnerReleaseOutcome {
        let value = self.value.take();

        let Some(value) = value else {
            return FinalOwnerReleaseOutcome::Clean;
        };
        // An unrelated host unwind still permits verified payload cleanup before charge release.
        match catch_unwind(AssertUnwindSafe(|| drop(value))) {
            Ok(()) => match self.lease.release_after_verified_storage_drop() {
                RetainedLeaseReleaseOutcome::Clean => FinalOwnerReleaseOutcome::Clean,
                RetainedLeaseReleaseOutcome::ChargeReleaseUnverified => {
                    FinalOwnerReleaseOutcome::ChargeReleaseUnverified
                }
            },
            Err(payload) => {
                observe_retained_payload_drop_failure(self.lease.get());
                discard_untrusted_panic_payload(payload);
                FinalOwnerReleaseOutcome::StorageReleaseUnverified
            }
        }
    }
}

impl<T> FinalOwnerInnerDrop for RetainedFinalOwnerInner<T> {
    fn release_for_drop(&mut self) {
        let _ = self.release_retained();
    }

    #[cfg(test)]
    fn record_share(&self) {
        self.share_calls.fetch_add(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    fn share_call_count(&self) -> usize {
        self.share_calls.load(Ordering::Relaxed)
    }
}

impl<T> FinalOwnerAllocation<RetainedFinalOwnerInner<T>> {
    fn value(&self) -> &T {
        self.inner().value()
    }

    fn lease(&self) -> &RetainedLease {
        self.inner().lease()
    }

    fn release(self) -> FinalOwnerReleaseOutcome {
        let Some(mut inner) = self.into_unique_inner() else {
            return FinalOwnerReleaseOutcome::Clean;
        };
        let outcome = inner.release_retained();
        drop(inner);
        outcome
    }
}

pub(super) struct UnarmedRetainedFinalOwner<T> {
    unique: UniqueArc<RetainedFinalOwnerInner<T>>,
}

impl<T> UnarmedRetainedFinalOwner<T> {
    pub(super) fn try_allocate() -> Result<Self, FinalOwnerAllocationError> {
        #[cfg(test)]
        if take_injected_final_owner_allocation_failure() {
            return Err(FinalOwnerAllocationError::AllocationFailed);
        }

        #[cfg(test)]
        RETAINED_FINAL_OWNER_ALLOCATOR_ENTRIES.with(|entries| {
            entries.set(entries.get().saturating_add(1));
        });

        let unique = UniqueArc::try_new(RetainedFinalOwnerInner::unarmed())
            .map_err(|_| FinalOwnerAllocationError::AllocationFailed)?;
        Ok(Self { unique })
    }

    pub(super) fn arm(
        mut self,
        value: T,
        lease: RetainedLease,
    ) -> FinalOwnerAllocation<RetainedFinalOwnerInner<T>> {
        self.unique.lease.arm(lease);
        self.unique.value = Some(value);
        FinalOwnerAllocation::from_shared(self.unique.shareable())
    }
}

#[cfg(test)]
pub(crate) fn test_retained_final_owner_allocator_entries() -> usize {
    RETAINED_FINAL_OWNER_ALLOCATOR_ENTRIES.with(std::cell::Cell::get)
}

fn observe_retained_payload_drop_failure(lease: &AdmissionLease<PhysicalStorageAccount>) {
    let _ = lease
        .owner
        .record_poison(AccountPoisonReason::RetainedStorageReleaseUnverified);
}

impl AdmissionOwner for PhysicalStorageAccount {
    fn release_admission(&self, charge: AdmissionCharge) {
        let _ = self.release_retained_charge(charge);
    }
}

pub(super) struct RetainedPayload<T> {
    pub(super) value: T,
    pub(super) charge: AdmissionCharge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RetainedSetId(u64);

static NEXT_RETAINED_SET_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(test)]
std::thread_local! {
    static RETAINED_SET_ID_REQUESTS: std::cell::Cell<usize> = const {
        std::cell::Cell::new(0)
    };
}

#[cfg(test)]
pub(super) fn test_retained_set_id_requests() -> usize {
    RETAINED_SET_ID_REQUESTS.with(std::cell::Cell::get)
}

pub(super) fn try_next_retained_set_id() -> Option<RetainedSetId> {
    #[cfg(test)]
    RETAINED_SET_ID_REQUESTS.with(|requests| {
        requests.set(requests.get().saturating_add(1));
    });
    NEXT_RETAINED_SET_ID
        .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            current.checked_add(1)
        })
        .ok()
        .map(RetainedSetId)
}

/// One immutable allocation whose physical charge follows its final actual shared owner.
pub(super) struct RetainedAllocation<T> {
    pub(super) inner: FinalOwnerAllocation<RetainedFinalOwnerInner<RetainedPayload<T>>>,
}

impl<T> RetainedAllocation<T> {
    pub(super) fn release_storage(self) -> FinalOwnerReleaseOutcome {
        self.inner.release()
    }

    pub(super) fn charged_bytes(&self) -> u64 {
        self.inner.value().charge.bytes
    }

    pub(super) fn charged_allocations(&self) -> u64 {
        self.inner.value().charge.allocations
    }

    pub(super) fn belongs_to(&self, account: &PhysicalStorageAccount) -> bool {
        self.inner.lease().owner.is_same_account(account)
    }

    #[cfg(test)]
    pub(super) fn share_after_test_admission(&self) -> Self {
        Self {
            inner: self.inner.share(),
        }
    }

    #[cfg(test)]
    pub(super) fn share_call_count(&self) -> usize {
        self.inner.share_call_count()
    }
}

impl<T> AsRef<T> for RetainedAllocation<T> {
    fn as_ref(&self) -> &T {
        &self.inner.value().value
    }
}

impl<T> fmt::Debug for RetainedAllocation<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RetainedAllocation")
            .field("charged_bytes", &self.charged_bytes())
            .field("charged_allocations", &self.charged_allocations())
            .finish_non_exhaustive()
    }
}

/// Failure before a retained allocation becomes observable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum RetainedAllocationError {
    InlinePayloadTooLarge {
        bytes: usize,
        limit: usize,
    },
    AccountPoisoned(AccountPoisoned),
    /// The account was poisoned after this retain admission; its physical charge remains coupled.
    AccountPoisonedWithRetainedCharge(AccountPoisoned),
    AccountingOverflow,
    ByteLimitExceeded {
        requested: u64,
        limit: u64,
    },
    AllocationLimitExceeded {
        requested: u64,
        limit: u64,
    },
    /// A trusted retained payload constructor violated its prequalified shape contract.
    ConstructionInvariantUnverified,
    AllocationFailed,
    ChargeReleaseUnverified,
}

impl RetainedAllocationError {
    /// Whether failure containment retained the physical charge because storage release was not
    /// proven.
    pub const fn charge_retained(&self) -> bool {
        matches!(
            self,
            Self::ConstructionInvariantUnverified
                | Self::ChargeReleaseUnverified
                | Self::AccountPoisonedWithRetainedCharge(_)
        )
    }
}

impl fmt::Display for RetainedAllocationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InlinePayloadTooLarge { bytes, limit } => write!(
                formatter,
                "retained inline payload uses {bytes} bytes, exceeding limit {limit}"
            ),
            Self::AccountPoisoned(cause) => cause.fmt(formatter),
            Self::AccountPoisonedWithRetainedCharge(cause) => {
                write!(
                    formatter,
                    "{cause}; retained physical charge remains fail-closed"
                )
            }
            Self::AccountingOverflow => {
                formatter.write_str("retained allocation accounting overflowed")
            }
            Self::ByteLimitExceeded { requested, limit } => write!(
                formatter,
                "retained bytes {requested} exceed physical account limit {limit}"
            ),
            Self::AllocationLimitExceeded { requested, limit } => write!(
                formatter,
                "retained allocation count {requested} exceeds physical account limit {limit}"
            ),
            Self::ConstructionInvariantUnverified => formatter.write_str(
                "retained payload construction violated a qualified invariant; physical charge remains retained",
            ),
            Self::AllocationFailed => formatter.write_str("retained shared allocation failed"),
            Self::ChargeReleaseUnverified => formatter
                .write_str("retained physical charge release failed and remains fail-closed"),
        }
    }
}

impl std::error::Error for RetainedAllocationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::AccountPoisoned(cause) | Self::AccountPoisonedWithRetainedCharge(cause) => {
                Some(cause)
            }
            _ => None,
        }
    }
}

pub(super) fn map_retained_admission_error(error: AdmissionError) -> RetainedAllocationError {
    match error {
        AdmissionError::AccountingOverflow => RetainedAllocationError::AccountingOverflow,
        AdmissionError::ByteLimitExceeded { requested, limit } => {
            RetainedAllocationError::ByteLimitExceeded { requested, limit }
        }
        AdmissionError::AllocationLimitExceeded { requested, limit } => {
            RetainedAllocationError::AllocationLimitExceeded { requested, limit }
        }
    }
}

pub(super) fn map_retained_final_owner_error(
    error: FinalOwnerAllocationError,
) -> RetainedAllocationError {
    match error {
        FinalOwnerAllocationError::AccountingOverflow => {
            RetainedAllocationError::AccountingOverflow
        }
        FinalOwnerAllocationError::AllocationFailed => RetainedAllocationError::AllocationFailed,
    }
}
