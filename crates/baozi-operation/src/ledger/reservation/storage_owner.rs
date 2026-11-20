use super::{LedgerState, OperationOwner, ReservationCore, release_storage_positioned_locked};
use crate::ledger::storage::lock_storage;
use std::sync::{Arc, Mutex, Weak};

trait StorageAttributionOwner: Send + Sync + std::panic::RefUnwindSafe {
    fn release(&self, dimension_position: usize, bytes: u64, retained_output: bool);
}

impl<D> StorageAttributionOwner for Mutex<Option<LedgerState<D>>>
where
    D: Copy + Send + Sync + 'static,
{
    fn release(&self, dimension_position: usize, bytes: u64, retained_output: bool) {
        release_storage_positioned_locked(
            &mut lock_storage(self),
            dimension_position,
            bytes,
            retained_output,
        );
    }
}

/// The original ledger edge and positioned attribution, independent of producer labels.
/// Arc/Weak coercion changes pointer metadata without allocating another owner or header.
#[must_use = "storage attribution must remain coupled to its physical owner"]
pub(crate) struct RetainedStorageAttribution {
    owner: Option<Arc<dyn StorageAttributionOwner>>,
    retained_output_owner: Option<Weak<dyn StorageAttributionOwner>>,
    pub(in crate::ledger) dimension_position: usize,
    pub(in crate::ledger) bytes: u64,
    pub(in crate::ledger) retained_output: bool,
    pub(in crate::ledger) active: bool,
}

impl RetainedStorageAttribution {
    pub(crate) const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(crate) const fn is_at(&self, dimension_position: usize) -> bool {
        self.dimension_position == dimension_position
    }

    pub(in crate::ledger) fn is_owned_by<D>(
        &self,
        owner: &Arc<Mutex<Option<LedgerState<D>>>>,
    ) -> bool {
        let original = Arc::as_ptr(owner).cast::<()>();
        // The original Arc/Weak keeps its allocation header alive, so this data pointer
        // cannot be reused while the attribution still carries that ledger edge.
        self.owner
            .as_ref()
            .is_some_and(|candidate| Arc::as_ptr(candidate).cast::<()>() == original)
            || self
                .retained_output_owner
                .as_ref()
                .is_some_and(|candidate| candidate.as_ptr().cast::<()>() == original)
    }

    pub(in crate::ledger) fn disarm_after_merge(&mut self) {
        self.active = false;
        self.bytes = 0;
        self.retained_output = false;
        self.owner = None;
        self.retained_output_owner = None;
    }

    pub(super) fn take<O, D>(core: &mut ReservationCore<O, D>) -> Self
    where
        O: OperationOwner,
        D: Copy + Send + Sync + 'static,
    {
        let attribution = Self {
            owner: core
                .owner
                .take()
                .map(|owner| -> Arc<dyn StorageAttributionOwner> { owner }),
            retained_output_owner: core
                .retained_output_owner
                .take()
                .map(|owner| -> Weak<dyn StorageAttributionOwner> { owner }),
            dimension_position: core.dimension_position,
            bytes: core.bytes,
            retained_output: core.retained_output,
            active: core.active,
        };
        core.active = false;
        attribution
    }
}

impl Drop for RetainedStorageAttribution {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let retained_owner;
        let owner = match self.owner.as_ref() {
            Some(owner) => owner,
            None => {
                retained_owner = self.retained_output_owner.as_ref().and_then(Weak::upgrade);
                let Some(owner) = retained_owner.as_ref() else {
                    return;
                };
                owner
            }
        };
        owner.release(self.dimension_position, self.bytes, self.retained_output);
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{
        CounterClass, DimensionPolicy, Ledger, LedgerCause, LedgerLimits, PublicationState,
    };
    use crate::retained::RetainedStorage;
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    struct Owner;
    impl OperationOwner for Owner {}
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Dimension {
        Scratch,
        Output,
    }
    fn ledger() -> Ledger<Owner, Dimension> {
        Ledger::try_new(
            LedgerLimits::new(
                4096,
                [Dimension::Scratch, Dimension::Output]
                    .into_iter()
                    .map(|dimension| (dimension, DimensionPolicy::reservable_bytes(0, 0, 4096))),
            )
            .unwrap(),
        )
        .unwrap()
    }

    struct PayloadDrop<'a> {
        bytes: Vec<u8>,
        dropped: &'a Cell<bool>,
    }

    impl Drop for PayloadDrop<'_> {
        fn drop(&mut self) {
            drop(std::mem::take(&mut self.bytes));
            self.dropped.set(true);
        }
    }

    fn assert_retired_balances(owner: &Mutex<Option<LedgerState<Dimension>>>, peak: u64) {
        let state = lock_storage(owner);
        assert_eq!(state.publication, PublicationState::Published);
        assert_eq!(state.current_live_bytes, 0);
        assert_eq!(state.active_reservations, 0);
        assert_eq!(state.retained_output_bytes, 0);
        assert_eq!(state.retained_output_reservations, 0);
        assert_eq!(state.peak_live_bytes, peak);
        for row in &state.dimensions {
            assert_eq!(row.state.current_live_bytes, 0);
            assert_eq!(row.state.retained_output_bytes, 0);
        }
    }

    #[test]
    fn retired_typed_reservation_release_with_upgraded_owner_is_inert() {
        for bytes in [0, 7] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(1, bytes).unwrap();
            reservation.retain_for_output().unwrap();
            let payload_dropped = Cell::new(false);
            let payload = PayloadDrop {
                bytes: vec![7; bytes as usize],
                dropped: &payload_dropped,
            };

            drop(payload);
            assert!(payload_dropped.get());
            // A release can upgrade Weak before completion and acquire the lock afterward.
            let upgraded = reservation
                .core
                .retained_output_owner
                .as_ref()
                .unwrap()
                .upgrade()
                .unwrap();
            ledger.seal_ordinary_work();
            ledger.finish_direct_output().unwrap();
            assert_retired_balances(&upgraded, bytes);
            drop(ledger);

            // The pinned edge lets the real typed Drop reach the already-retired state.
            let released = catch_unwind(AssertUnwindSafe(|| drop(reservation)));
            assert!(released.is_ok(), "retired typed release must not panic");
            assert_retired_balances(&upgraded, bytes);
        }
    }

    #[test]
    fn retired_erased_attribution_release_with_upgraded_owner_is_inert() {
        for bytes in [7, 0] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(1, bytes).unwrap();
            reservation.retain_for_output().unwrap();
            let payload_dropped = Cell::new(false);
            let storage = RetainedStorage::new(
                PayloadDrop {
                    bytes: vec![7; bytes as usize],
                    dropped: &payload_dropped,
                },
                Some(reservation.take_storage_owner()),
            );
            drop(reservation);
            let (payload, attribution) = storage.into_parts();
            let attribution = attribution.unwrap();

            drop(payload);
            assert!(payload_dropped.get());
            let upgraded = attribution
                .retained_output_owner
                .as_ref()
                .unwrap()
                .upgrade()
                .unwrap();
            // A typed Weak permits observation without independently pinning the state.
            let observed = Arc::downgrade(ledger.state.shared().unwrap());
            ledger.seal_ordinary_work();
            ledger.finish_direct_output().unwrap();
            assert_retired_balances(&observed.upgrade().unwrap(), bytes);
            drop(ledger);

            // Erased Drop dispatches through the actual StorageAttributionOwner release.
            let released = catch_unwind(AssertUnwindSafe(|| drop(attribution)));
            assert!(released.is_ok(), "retired erased release must not panic");
            assert_retired_balances(&observed.upgrade().unwrap(), bytes);
            drop(upgraded);
        }
    }

    #[test]
    fn merging_live_owners_preserves_actual_classification_and_aggregate_peaks() {
        for (bytes, source_retained, root_retained) in [
            (7, false, false),
            (7, false, true),
            (7, true, false),
            (7, true, true),
            (0, false, false),
            (0, true, false),
        ] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(0, bytes).unwrap();
            let mut root = ledger.reserve(1, 2).unwrap();
            if source_retained {
                reservation.retain_for_output().unwrap();
            }
            let mut source = RetainedStorage::new(
                vec![7_u8; bytes as usize],
                Some(reservation.take_storage_owner()),
            )
            .into_parts();
            drop(reservation);
            if root_retained {
                root.retain_for_output().unwrap();
            }
            let mut root = Some(root);
            ledger
                .view()
                .storage_view()
                .merge_retained_into(source.1.as_mut().unwrap(), &mut root, 1)
                .unwrap();
            {
                let state = ledger.state.read();
                assert_eq!(state.current_live_bytes, bytes + 2);
                assert_eq!(state.peak_live_bytes, bytes + 2);
                assert_eq!(state.active_reservations, 1);
                assert_eq!(state.retained_output_reservations, u64::from(root_retained));
                assert_eq!(
                    state.retained_output_bytes,
                    if root_retained { bytes + 2 } else { 0 }
                );
                assert_eq!(state.dimensions[0].state.current_live_bytes, 0);
                assert_eq!(state.dimensions[0].state.retained_output_bytes, 0);
                assert_eq!(state.dimensions[0].state.peak_live_bytes, bytes);
                assert_eq!(state.dimensions[1].state.current_live_bytes, bytes + 2);
                assert_eq!(state.dimensions[1].state.peak_live_bytes, bytes + 2);
                assert_eq!(
                    state.dimensions[1].state.retained_output_bytes,
                    state.retained_output_bytes
                );
            }
            assert_eq!(root.as_ref().unwrap().bytes(), bytes + 2);
            assert_eq!(root.as_ref().unwrap().core.retained_output, root_retained);
            let attribution = source.1.as_ref().unwrap();
            assert!(!attribution.active);
            assert!(attribution.owner.is_none());
            assert!(attribution.retained_output_owner.is_none());
            assert_eq!(
                ledger.view().storage_view().merge_retained_into(
                    source.1.as_mut().unwrap(),
                    &mut root,
                    1
                ),
                Err(LedgerCause::OwnerMismatch)
            );
            drop(source);
            assert_eq!(ledger.state.read().current_live_bytes, bytes + 2);
            let mut root = root.unwrap();
            root.retain_for_output().unwrap();
            assert_eq!(ledger.state.read().retained_output_bytes, bytes + 2);
            assert_eq!(ledger.state.read().retained_output_reservations, 1);
            drop(root);
            assert_eq!(ledger.state.read().current_live_bytes, 0);
            assert_eq!(ledger.state.read().active_reservations, 0);
            assert_eq!(ledger.state.read().retained_output_bytes, 0);
            assert_eq!(ledger.state.read().retained_output_reservations, 0);
            assert_eq!(ledger.state.read().peak_live_bytes, bytes + 2);
            assert_eq!(
                ledger.state.read().dimensions[0].state.peak_live_bytes,
                bytes
            );
            assert_eq!(
                ledger.state.read().dimensions[1].state.peak_live_bytes,
                bytes + 2
            );
        }
    }

    #[test]
    fn merge_denial_preserves_both_tokens_and_all_original_storage_rows() {
        for retained in [false, true] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(0, 7).unwrap();
            let mut root = ledger.reserve(1, 2).unwrap();
            if retained {
                reservation.retain_for_output().unwrap();
            }
            let mut source =
                RetainedStorage::new(vec![7_u8; 7], Some(reservation.take_storage_owner()))
                    .into_parts();
            drop(reservation);
            root.retain_for_output().unwrap();
            let mut root = Some(root);
            ledger
                .tighten_dimension_policy(1, DimensionPolicy::reservable_bytes(0, 0, 8))
                .unwrap();
            let before = format!("{:?}", *ledger.state.read());
            assert_eq!(
                ledger.view().storage_view().merge_retained_into(
                    source.1.as_mut().unwrap(),
                    &mut root,
                    1
                ),
                Err(LedgerCause::LimitExceeded {
                    class: CounterClass::Live,
                    dimension: Dimension::Output,
                    value: 9,
                    limit: 8,
                })
            );
            assert_eq!(format!("{:?}", *ledger.state.read()), before);
            let attribution = source.1.as_ref().unwrap();
            assert_eq!(
                (attribution.bytes(), root.as_ref().unwrap().bytes()),
                (7, 2)
            );
            assert!(attribution.active && root.as_ref().unwrap().core.active);
            assert_eq!(attribution.retained_output, retained);
            assert!(root.as_ref().unwrap().core.retained_output);

            let mut empty_root = None;
            assert_eq!(
                ledger.view().storage_view().merge_retained_into(
                    source.1.as_mut().unwrap(),
                    &mut empty_root,
                    1,
                ),
                Err(LedgerCause::LimitExceeded {
                    class: CounterClass::Live,
                    dimension: Dimension::Output,
                    value: 9,
                    limit: 8,
                })
            );
            assert!(empty_root.is_none());
            assert_eq!(format!("{:?}", *ledger.state.read()), before);

            // Erased dimension labels still require the exact original ledger allocation.
            let mut other = Ledger::<Owner, u8>::try_new(
                LedgerLimits::new(
                    4096,
                    [(0_u8, DimensionPolicy::reservable_bytes(0, 0, 4096))].into_iter(),
                )
                .unwrap(),
            )
            .unwrap();
            let mut foreign_reservation = other.reserve(0, 1).unwrap();
            if retained {
                foreign_reservation.retain_for_output().unwrap();
            }
            let mut foreign =
                RetainedStorage::new(vec![1_u8], Some(foreign_reservation.take_storage_owner()))
                    .into_parts();
            drop(foreign_reservation);
            let other_before = format!("{:?}", *other.state.read());
            assert_eq!(
                ledger.view().storage_view().merge_retained_into(
                    foreign.1.as_mut().unwrap(),
                    &mut root,
                    1
                ),
                Err(LedgerCause::OwnerMismatch)
            );
            assert_eq!(format!("{:?}", *ledger.state.read()), before);
            assert_eq!(format!("{:?}", *other.state.read()), other_before);
            assert_eq!(foreign.1.as_ref().unwrap().bytes(), 1);

            ledger.state.write().dimensions[1].state.current_live_bytes = u64::MAX;
            let overflow_before = format!("{:?}", *ledger.state.read());
            assert_eq!(
                ledger.view().storage_view().merge_retained_into(
                    source.1.as_mut().unwrap(),
                    &mut root,
                    1
                ),
                Err(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension: Dimension::Output,
                })
            );
            assert_eq!(format!("{:?}", *ledger.state.read()), overflow_before);
            assert_eq!(source.1.as_ref().unwrap().bytes(), 7);
            assert_eq!(root.as_ref().unwrap().bytes(), 2);
            ledger.state.write().dimensions[1].state.current_live_bytes = 2;
            drop((source, root));
            assert_eq!(ledger.state.read().current_live_bytes, 0);
            assert_eq!(ledger.state.read().active_reservations, 0);
        }
    }

    #[test]
    fn storage_transfer_keeps_the_original_arc_positions_and_weak_rollback() {
        for (bytes, classify_before_transfer) in [(7, false), (7, true), (0, false), (0, true)] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(1, bytes).unwrap();
            let zero = ledger.reserve(0, 0).unwrap();
            let original = Arc::downgrade(reservation.core.owner.as_ref().unwrap());
            assert_eq!(original.strong_count(), 3);
            assert_eq!(reservation.core.dimension_position, 1);
            if classify_before_transfer {
                reservation.retain_for_output().unwrap();
            }
            let attribution = reservation.take_storage_owner();
            assert!(reservation.core.owner.is_none());
            assert!(reservation.core.retained_output_owner.is_none());
            assert!(!reservation.core.active);
            let transferred_pointer = if classify_before_transfer {
                attribution
                    .retained_output_owner
                    .as_ref()
                    .unwrap()
                    .as_ptr()
                    .cast::<()>()
            } else {
                Arc::as_ptr(attribution.owner.as_ref().unwrap()).cast::<()>()
            };
            assert_eq!(transferred_pointer, original.as_ptr().cast::<()>());
            assert_eq!(
                original.strong_count(),
                if classify_before_transfer { 2 } else { 3 }
            );
            assert_eq!(attribution.owner.is_none(), classify_before_transfer);
            assert_eq!(
                original.strong_count(),
                if classify_before_transfer { 2 } else { 3 }
            );
            drop(reservation);
            assert_eq!(ledger.state.read().current_live_bytes, bytes);
            assert_eq!(ledger.state.read().active_reservations, 2);
            assert_eq!(
                ledger.dimension_state(1).unwrap().current_live_bytes(),
                bytes
            );
            assert_eq!(ledger.dimension_state(0).unwrap().current_live_bytes(), 0);
            drop(attribution);
            assert_eq!(ledger.state.read().current_live_bytes, 0);
            assert_eq!(ledger.state.read().active_reservations, 1);
            assert_eq!(ledger.dimension_state(1).unwrap().current_live_bytes(), 0);
            assert_eq!(ledger.state.read().peak_live_bytes, bytes);
            drop(zero);
            assert_eq!(ledger.state.read().active_reservations, 0);
        }
    }

    #[test]
    fn classification_preserves_owner_mismatch_and_overflow_without_partial_updates() {
        let mut ledger = ledger();
        let mut typed = ledger.reserve(1, 1).unwrap();
        let mut reservation = ledger.reserve(1, 1).unwrap();
        let attribution = reservation.take_storage_owner();
        let owner = ledger.state.shared().unwrap();
        lock_storage(owner).publication = PublicationState::Published;
        assert_eq!(typed.retain_for_output(), Err(LedgerCause::OwnerMismatch));
        {
            let mut state = lock_storage(owner);
            state.publication = PublicationState::Open;
            state.dimensions[1].state.retained_output_bytes = u64::MAX;
        }
        assert_eq!(
            typed.retain_for_output(),
            Err(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })
        );
        {
            let mut state = lock_storage(owner);
            assert_eq!(state.current_live_bytes, 2);
            assert_eq!(state.active_reservations, 2);
            assert_eq!(state.retained_output_bytes, 0);
            assert_eq!(state.retained_output_reservations, 0);
            assert_eq!(state.dimensions[1].state.retained_output_bytes, u64::MAX);
            state.dimensions[1].state.retained_output_bytes = 0;
        }
        assert!(attribution.owner.is_some());
        assert!(!attribution.retained_output);
        drop((attribution, typed));
        assert_eq!(ledger.state.read().current_live_bytes, 0);
        assert_eq!(ledger.state.read().active_reservations, 0);
    }
}
