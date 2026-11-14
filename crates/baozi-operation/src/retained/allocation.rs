//! Allocation-bound invocation storage, refunded only after its actual final owner dies.

use super::final_owner::{
    FinalOwnerAllocation, FinalOwnerInnerDrop, unreachable_final_owner_state,
};
use crate::ledger::RetainedStorageAttribution;
use std::fmt;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use triomphe::UniqueArc;

mod storage;
pub use storage::{RetainedStorage, SharedRetainedStorage};

/// Bounds the complete ownership header moved out of the final shared allocation.
pub(crate) const MAX_RETAINED_INLINE_BYTES: usize = 4 * 1024;

#[cfg(test)]
std::thread_local! {
    static RETAINED_FINAL_OWNER_ALLOCATOR_ENTRIES: std::cell::Cell<usize> = const {
        std::cell::Cell::new(0)
    };
}

pub(super) struct RetainedFinalOwnerInner<T> {
    value: Option<T>,
    attribution: Option<RetainedStorageAttribution>,
    #[cfg(test)]
    share_calls: AtomicUsize,
}

impl<T> RetainedFinalOwnerInner<T> {
    const fn unarmed() -> Self {
        Self {
            value: None,
            attribution: None,
            #[cfg(test)]
            share_calls: AtomicUsize::new(0),
        }
    }

    fn armed(value: T, attribution: RetainedStorageAttribution) -> Self {
        Self {
            value: Some(value),
            attribution: Some(attribution),
            #[cfg(test)]
            share_calls: AtomicUsize::new(0),
        }
    }

    fn value(&self) -> &T {
        self.value
            .as_ref()
            .unwrap_or_else(|| unreachable_final_owner_state())
    }

    fn release_retained(&mut self) {
        drop(self.value.take());
        drop(self.attribution.take());
    }
}

impl<T> FinalOwnerInnerDrop for RetainedFinalOwnerInner<T> {
    fn release_for_drop(&mut self) {
        self.release_retained();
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

pub(super) struct UnarmedRetainedFinalOwner<T> {
    unique: UniqueArc<RetainedFinalOwnerInner<T>>,
}

impl<T> UnarmedRetainedFinalOwner<T> {
    fn try_allocate() -> Result<Self, RetainedAllocationError> {
        #[cfg(test)]
        if super::take_injected_final_owner_allocation_failure() {
            return Err(RetainedAllocationError::AllocationFailed);
        }
        #[cfg(test)]
        RETAINED_FINAL_OWNER_ALLOCATOR_ENTRIES.with(|entries| entries.set(entries.get() + 1));
        let unique = UniqueArc::try_new(RetainedFinalOwnerInner::unarmed())
            .map_err(|_| RetainedAllocationError::AllocationFailed)?;
        Ok(Self { unique })
    }

    fn arm(
        mut self,
        value: T,
        attribution: RetainedStorageAttribution,
    ) -> FinalOwnerAllocation<RetainedFinalOwnerInner<T>> {
        self.unique.value = Some(value);
        self.unique.attribution = Some(attribution);
        FinalOwnerAllocation::from_shared(self.unique.shareable())
    }
}

#[cfg(test)]
pub(crate) fn test_retained_final_owner_allocator_entries() -> usize {
    RETAINED_FINAL_OWNER_ALLOCATOR_ENTRIES.with(std::cell::Cell::get)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetainedAllocationError {
    InlinePayloadTooLarge { bytes: usize, limit: usize },
    AccountingOverflow,
    AllocationFailed,
}

impl fmt::Display for RetainedAllocationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InlinePayloadTooLarge { bytes, limit } => write!(
                formatter,
                "retained ownership header uses {bytes} bytes, exceeding limit {limit}"
            ),
            Self::AccountingOverflow => {
                formatter.write_str("retained allocation layout overflowed")
            }
            Self::AllocationFailed => formatter.write_str("retained shared allocation failed"),
        }
    }
}
impl std::error::Error for RetainedAllocationError {}
