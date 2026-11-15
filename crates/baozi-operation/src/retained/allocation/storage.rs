//! Fixed parent backing and independently attributed immutable shared children.

use super::{
    FinalOwnerAllocation, MAX_RETAINED_INLINE_BYTES, RetainedAllocationError,
    RetainedFinalOwnerInner, UnarmedRetainedFinalOwner,
};
use crate::ledger::{RetainedStorageAttribution, RetainedStorageAttributionError};
use std::mem::size_of;

/// Inline host-owned storage, destroyed before its original invocation attribution.
///
/// Its containing allocation covers this inline header. No consuming or mutable payload
/// accessor can move backing out of its attributed owner. Known host payloads use ordinary
/// Rust destruction; arbitrary extension destructor quarantine belongs to the extension host.
#[must_use = "storage must keep its payload and invocation attribution together"]
pub struct RetainedStorage<T> {
    inner: RetainedFinalOwnerInner<T>,
}

/// One immutable allocation whose single attribution follows its last actual alias.
/// Its actual shared header and backing capacity are admitted before construction.
pub struct SharedRetainedStorage<T> {
    allocation: FinalOwnerAllocation<RetainedFinalOwnerInner<T>>,
}

impl<T> SharedRetainedStorage<T> {
    pub(crate) fn header_bytes() -> Result<u64, RetainedAllocationError> {
        let bytes = size_of::<RetainedFinalOwnerInner<T>>();
        if bytes > MAX_RETAINED_INLINE_BYTES {
            return Err(RetainedAllocationError::InlinePayloadTooLarge {
                bytes,
                limit: MAX_RETAINED_INLINE_BYTES,
            });
        }
        FinalOwnerAllocation::<RetainedFinalOwnerInner<T>>::checked_layout_bytes()
            .ok_or(RetainedAllocationError::AccountingOverflow)
    }

    pub(crate) fn try_new(
        value: T,
        attribution: RetainedStorageAttribution,
    ) -> Result<Self, RetainedAllocationError> {
        let unarmed = match UnarmedRetainedFinalOwner::try_allocate() {
            Ok(unarmed) => unarmed,
            Err(cause) => {
                drop(value);
                drop(attribution);
                return Err(cause);
            }
        };
        Ok(Self {
            allocation: unarmed.arm(value, attribution),
        })
    }

    pub(crate) fn share(&self) -> Self {
        Self {
            allocation: self.allocation.share(),
        }
    }
}

impl<T> AsRef<T> for SharedRetainedStorage<T> {
    fn as_ref(&self) -> &T {
        self.allocation.inner().value()
    }
}

impl<T> RetainedStorage<T> {
    pub(crate) fn new(value: T, attribution: RetainedStorageAttribution) -> Self {
        Self {
            inner: RetainedFinalOwnerInner::armed(value, attribution),
        }
    }

    /// Classifies the same owner for completion without detaching its original attribution.
    pub fn prepare_retained_output(&mut self) -> Result<(), RetainedStorageAttributionError> {
        self.inner
            .attribution
            .as_mut()
            .expect("live storage owns its attribution")
            .retain_for_output()
    }
}

impl<T> RetainedStorage<Vec<SharedRetainedStorage<T>>> {
    /// Replaces one independently attributed child in an existing host-selected slot.
    ///
    /// Parent backing and capacity stay fixed. Both children keep their original invocation
    /// attribution; the caller retires the returned child after publishing its replacement.
    ///
    /// # Panics
    ///
    /// Panics if the host has not selected an existing child slot.
    pub fn replace_member(
        &mut self,
        index: usize,
        replacement: SharedRetainedStorage<T>,
    ) -> SharedRetainedStorage<T> {
        let children = self
            .inner
            .value
            .as_mut()
            .expect("live unique storage owns its payload");
        std::mem::replace(&mut children[index], replacement)
    }
}

impl<T> AsRef<T> for RetainedStorage<T> {
    fn as_ref(&self) -> &T {
        self.inner.value()
    }
}

impl<T> Drop for RetainedStorage<T> {
    fn drop(&mut self) {
        self.inner.release_retained();
    }
}

#[cfg(test)]
mod tests;
