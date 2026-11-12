//! Inline retained storage using the same release mechanism as shared allocations.
//!
//! This module is a child of `allocation`: construction stays inside the physical subsystem, while
//! the allocation's header can live in a containing table or output owner. A separately admitted
//! shared header is unnecessary for each owned path or vector.

use super::{
    AdmissionCharge, FinalOwnerReleaseOutcome, MAX_RETAINED_INLINE_BYTES, PhysicalStorageAccount,
    RetainedAllocation, RetainedAllocationError, RetainedFinalOwnerInner, RetainedLeaseGuard,
    RetainedPayload, UnarmedRetainedFinalOwner, map_retained_final_owner_error,
};
use crate::ledger::{RetainedStorageAttribution, RetainedStorageAttributionError};
use crate::retained::account::AccountPoisonReason;
use crate::retained::physical::PendingRetainedAdmission;
use std::mem::size_of;

/// An inline storage header inseparable from its physical lease.
///
/// Its containing allocation covers the inline header. Its physical admission covers only
/// the planned backing allocations owned by `T`. Children with
/// their own storage owners must not also contribute to the parent's allocation plan.
///
/// No consuming payload accessor or generic mutable payload borrow is provided: either could move
/// backing storage out while leaving its lease behind. This owner is not a publication capability;
/// its operation attribution must remain coupled by the enclosing operation-owned output.
///
/// This public type is hidden cross-crate integration for known host-owned payloads. Payloads are
/// destroyed normally; quarantine of arbitrary user-defined destructors is not part of this
/// contract. Extension owners contain their own destructor failures at their owning boundaries.
#[must_use = "retained storage must keep its payload and physical lease together"]
pub struct RetainedStorage<T> {
    inner: RetainedFinalOwnerInner<RetainedPayload<T>>,
    attribution: Option<RetainedStorageAttribution>,
}

/// A typed table whose immutable allocation can be shared across Scene generations.
///
/// The shared header uses the existing final-owner mechanism and is admitted once with the
/// table's backing capacities. Ordinary inline evidence storage does not require this header.
/// Like [`RetainedStorage`], this hidden integration type supports known host-owned payloads and
/// ordinary destruction, with no quarantine contract for arbitrary user-defined destructors.
pub struct SharedRetainedStorage<T> {
    allocation: Option<RetainedAllocation<T>>,
    attribution: Option<RetainedStorageAttribution>,
}

impl<T> SharedRetainedStorage<T> {
    pub(crate) fn header_bytes() -> Result<u64, RetainedAllocationError> {
        let bytes = size_of::<RetainedPayload<T>>();
        if bytes > MAX_RETAINED_INLINE_BYTES {
            return Err(RetainedAllocationError::InlinePayloadTooLarge {
                bytes,
                limit: MAX_RETAINED_INLINE_BYTES,
            });
        }
        super::FinalOwnerAllocation::<RetainedFinalOwnerInner<RetainedPayload<T>>>::checked_layout_bytes()
            .map_err(map_retained_final_owner_error)
    }

    pub(crate) fn with_attribution(mut self, attribution: RetainedStorageAttribution) -> Self {
        self.attribution = Some(attribution);
        self
    }

    pub(crate) fn belongs_to(&self, account: &PhysicalStorageAccount) -> bool {
        self.allocation
            .as_ref()
            .is_some_and(|allocation| allocation.belongs_to(account))
    }

    pub(in crate::retained) fn allocation(&self) -> &RetainedAllocation<T> {
        self.allocation
            .as_ref()
            .expect("a live typed owner retains its allocation")
    }

    pub(in crate::retained) fn from_allocation(allocation: RetainedAllocation<T>) -> Self {
        Self {
            allocation: Some(allocation),
            attribution: None,
        }
    }

    pub fn prepare_retained_output(&mut self) -> Result<(), RetainedStorageAttributionError> {
        if let Some(attribution) = &mut self.attribution {
            attribution.retain_for_output()?;
        }
        Ok(())
    }
}

impl<T> AsRef<T> for SharedRetainedStorage<T> {
    fn as_ref(&self) -> &T {
        self.allocation
            .as_ref()
            .expect("a live typed owner retains its allocation")
            .as_ref()
    }
}

impl<T> Drop for SharedRetainedStorage<T> {
    fn drop(&mut self) {
        let outcome = self
            .allocation
            .take()
            .map(RetainedAllocation::release_storage);
        if matches!(
            outcome,
            Some(FinalOwnerReleaseOutcome::ChargeReleaseUnverified)
        ) && let Some(attribution) = self.attribution.take()
        {
            std::mem::forget(attribution);
        }
    }
}

/// A pre-allocation admission consumed when its actual payload is bound.
pub(crate) struct RetainedStorageLease {
    guard: RetainedLeaseGuard,
    charge: AdmissionCharge,
}

impl RetainedStorageLease {
    pub(crate) fn try_bind_shared<T>(
        mut self,
        value: T,
    ) -> Result<SharedRetainedStorage<T>, RetainedAllocationError>
    where
        T: Send + Sync + 'static,
    {
        let unarmed = match UnarmedRetainedFinalOwner::<RetainedPayload<T>>::try_allocate() {
            Ok(unarmed) => unarmed,
            Err(cause) => {
                return Err(match self.bind(value).release_before_attribution() {
                    FinalOwnerReleaseOutcome::Clean => map_retained_final_owner_error(cause),
                    FinalOwnerReleaseOutcome::ChargeReleaseUnverified => {
                        RetainedAllocationError::ChargeReleaseUnverified
                    }
                });
            }
        };
        let lease = self
            .guard
            .lease
            .take()
            .expect("a retained admission owns its physical lease");
        let inner = unarmed.arm(
            RetainedPayload {
                value,
                charge: self.charge,
            },
            lease,
        );
        Ok(SharedRetainedStorage {
            allocation: Some(RetainedAllocation { inner }),
            attribution: None,
        })
    }
    pub(crate) fn record_unresolved(&self) {
        if let Some(lease) = &self.guard.lease {
            let _ = lease
                .owner
                .record_poison(AccountPoisonReason::OwnershipGraphUnverified);
        }
    }
    pub(crate) fn admitted_bytes(&self) -> u64 {
        self.charge.bytes
    }

    /// Qualifies unused backing-capacity headroom after the allocator's actual capacity is known.
    pub(crate) fn shrink_to(&mut self, bytes: u64) -> Result<(), RetainedAllocationError> {
        self.shrink_to_shape(bytes, self.charge.allocations)
    }

    /// Reconciles fixed actual backing facts before binding the admitted storage owner.
    pub(crate) fn shrink_to_shape(
        &mut self,
        bytes: u64,
        allocations: u64,
    ) -> Result<(), RetainedAllocationError> {
        let released_bytes = self
            .charge
            .bytes
            .checked_sub(bytes)
            .ok_or(RetainedAllocationError::ConstructionInvariantUnverified)?;
        let released_allocations = self
            .charge
            .allocations
            .checked_sub(allocations)
            .ok_or(RetainedAllocationError::ConstructionInvariantUnverified)?;
        if released_bytes == 0 && released_allocations == 0 {
            return Ok(());
        }
        let lease = self
            .guard
            .lease
            .as_mut()
            .ok_or(RetainedAllocationError::ConstructionInvariantUnverified)?;
        lease
            .owner
            .release_retained_charge(AdmissionCharge::new(released_bytes, released_allocations))
            .map_err(|_| RetainedAllocationError::ChargeReleaseUnverified)?;
        self.charge = AdmissionCharge::new(bytes, allocations);
        lease.charge = self.charge;
        Ok(())
    }
    pub(in crate::retained) fn from_admission(
        admission: &mut PendingRetainedAdmission<'_>,
    ) -> Self {
        let charge = admission.charge;
        let mut guard = RetainedLeaseGuard::unarmed();
        guard.arm(admission.commit_lease());
        Self { guard, charge }
    }

    pub(crate) fn bind<T>(mut self, value: T) -> RetainedStorage<T> {
        let mut inner = RetainedFinalOwnerInner::unarmed();
        inner.lease = std::mem::replace(&mut self.guard, RetainedLeaseGuard::unarmed());
        inner.value = Some(RetainedPayload {
            value,
            charge: self.charge,
        });
        RetainedStorage {
            inner,
            attribution: None,
        }
    }
}

impl<T> RetainedStorage<T> {
    pub(crate) fn with_attribution(mut self, attribution: RetainedStorageAttribution) -> Self {
        self.attribution = Some(attribution);
        self
    }

    /// Freezes the actual owner's operation attribution without ending its physical lease.
    pub fn prepare_retained_output(&mut self) -> Result<(), RetainedStorageAttributionError> {
        if let Some(attribution) = &mut self.attribution {
            attribution.retain_for_output()?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn belongs_to(&self, account: &PhysicalStorageAccount) -> bool {
        self.inner.lease().owner.is_same_account(account)
    }

    #[cfg(test)]
    pub(crate) fn charged_bytes(&self) -> u64 {
        self.inner.value().charge.bytes
    }

    #[cfg(test)]
    pub(crate) fn charged_allocations(&self) -> u64 {
        self.inner.value().charge.allocations
    }

    /// Destroys backing storage before the enclosing operation releases its attribution.
    pub(in crate::retained) fn release_before_attribution(mut self) -> FinalOwnerReleaseOutcome {
        let outcome = self.inner.release_retained();
        if matches!(outcome, FinalOwnerReleaseOutcome::ChargeReleaseUnverified)
            && let Some(attribution) = self.attribution.take()
        {
            std::mem::forget(attribution);
        }
        outcome
    }
}

impl<T> AsRef<T> for RetainedStorage<T> {
    fn as_ref(&self) -> &T {
        &self.inner.value().value
    }
}

impl<T> Drop for RetainedStorage<T> {
    fn drop(&mut self) {
        let outcome = self.inner.release_retained();
        if matches!(outcome, FinalOwnerReleaseOutcome::ChargeReleaseUnverified)
            && let Some(attribution) = self.attribution.take()
        {
            std::mem::forget(attribution);
        }
    }
}

#[cfg(test)]
mod tests;
