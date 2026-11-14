use std::alloc::Layout;
use std::sync::atomic::AtomicUsize;
use triomphe::{Arc, UniqueArc};

pub(super) trait FinalOwnerInnerDrop {
    fn release_for_drop(&mut self);

    #[cfg(test)]
    fn record_share(&self);

    #[cfg(test)]
    fn share_call_count(&self) -> usize;
}

pub(super) struct FinalOwnerAllocation<I: FinalOwnerInnerDrop> {
    shared: Option<Arc<I>>,
}

impl<I: FinalOwnerInnerDrop> FinalOwnerAllocation<I> {
    pub(super) fn from_shared(shared: Arc<I>) -> Self {
        Self {
            shared: Some(shared),
        }
    }

    pub(super) fn inner(&self) -> &I {
        match self.shared.as_ref() {
            Some(shared) => shared,
            None => unreachable_final_owner_state(),
        }
    }

    pub(super) fn checked_layout_bytes() -> Option<u64> {
        let (layout, _) = Layout::new::<AtomicUsize>()
            .extend(Layout::new::<I>())
            .ok()?;
        u64::try_from(layout.pad_to_align().size()).ok()
    }

    pub(super) fn share(&self) -> Self {
        let shared = match self.shared.as_ref() {
            Some(shared) => {
                #[cfg(test)]
                shared.record_share();
                Arc::clone(shared)
            }
            None => unreachable_final_owner_state(),
        };
        Self::from_shared(shared)
    }

    #[cfg(test)]
    pub(super) fn share_call_count(&self) -> usize {
        self.shared
            .as_ref()
            .map_or(0, |shared| shared.share_call_count())
    }

    fn release_for_drop(&mut self) {
        let Some(shared) = self.shared.take() else {
            return;
        };
        let Some(unique) = Arc::into_unique(shared) else {
            return;
        };
        let mut inner = UniqueArc::into_inner(unique);
        inner.release_for_drop();
        drop(inner);
    }
}

impl<I: FinalOwnerInnerDrop> Drop for FinalOwnerAllocation<I> {
    fn drop(&mut self) {
        self.release_for_drop();
    }
}

pub(super) fn unreachable_final_owner_state() -> ! {
    panic!("final-owner allocation was observed during destruction")
}
