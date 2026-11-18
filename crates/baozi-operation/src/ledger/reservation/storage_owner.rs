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
    dimension_position: usize,
    bytes: u64,
    retained_output: bool,
    active: bool,
}

impl RetainedStorageAttribution {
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

    #[test]
    fn merging_live_owners_preserves_actual_classification_and_aggregate_peaks() {
        for (bytes, root_retained) in [(7, false), (7, true), (0, false)] {
            let mut ledger = ledger();
            let mut source = ledger.reserve(0, bytes).unwrap();
            let mut root = ledger.reserve(1, 2).unwrap();
            source.retain_for_output().unwrap();
            if root_retained {
                root.retain_for_output().unwrap();
            }
            ledger
                .view()
                .storage_view()
                .merge_retained_into(&mut source, &mut root)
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
            assert_eq!(root.bytes(), bytes + 2);
            assert_eq!(root.core.retained_output, root_retained);
            assert!(!source.core.active);
            assert!(source.core.owner.is_none());
            assert!(source.core.retained_output_owner.is_none());
            assert_eq!(
                ledger
                    .view()
                    .storage_view()
                    .merge_retained_into(&mut source, &mut root),
                Err(LedgerCause::OwnerMismatch)
            );
            drop(source);
            assert_eq!(ledger.state.read().current_live_bytes, bytes + 2);
            root.retain_for_output().unwrap();
            assert_eq!(ledger.state.read().retained_output_bytes, bytes + 2);
            assert_eq!(ledger.state.read().retained_output_reservations, 1);
            drop(root);
            assert_eq!(ledger.state.read().current_live_bytes, 0);
            assert_eq!(ledger.state.read().active_reservations, 0);
            assert_eq!(ledger.state.read().retained_output_bytes, 0);
            assert_eq!(ledger.state.read().retained_output_reservations, 0);
        }
    }

    #[test]
    fn merge_denial_preserves_both_tokens_and_all_original_storage_rows() {
        let mut ledger = ledger();
        let mut source = ledger.reserve(0, 7).unwrap();
        let mut root = ledger.reserve(1, 2).unwrap();
        source.retain_for_output().unwrap();
        root.retain_for_output().unwrap();
        ledger
            .tighten_dimension_policy(1, DimensionPolicy::reservable_bytes(0, 0, 8))
            .unwrap();
        let before = format!("{:?}", *ledger.state.read());
        assert_eq!(
            ledger
                .view()
                .storage_view()
                .merge_retained_into(&mut source, &mut root),
            Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension: Dimension::Output,
                value: 9,
                limit: 8,
            })
        );
        assert_eq!(format!("{:?}", *ledger.state.read()), before);
        assert_eq!((source.bytes(), root.bytes()), (7, 2));
        assert!(source.core.active && root.core.active);
        assert!(source.core.retained_output && root.core.retained_output);

        let mut other = self::ledger();
        let mut foreign = other.reserve(0, 1).unwrap();
        let other_before = format!("{:?}", *other.state.read());
        assert_eq!(
            ledger
                .view()
                .storage_view()
                .merge_retained_into(&mut foreign, &mut root),
            Err(LedgerCause::OwnerMismatch)
        );
        assert_eq!(format!("{:?}", *ledger.state.read()), before);
        assert_eq!(format!("{:?}", *other.state.read()), other_before);
        assert_eq!(foreign.bytes(), 1);

        ledger.state.write().dimensions[1].state.current_live_bytes = u64::MAX;
        let overflow_before = format!("{:?}", *ledger.state.read());
        assert_eq!(
            ledger
                .view()
                .storage_view()
                .merge_retained_into(&mut source, &mut root),
            Err(LedgerCause::ArithmeticOverflow {
                class: CounterClass::Live,
                dimension: Dimension::Output,
            })
        );
        assert_eq!(format!("{:?}", *ledger.state.read()), overflow_before);
        assert_eq!((source.bytes(), root.bytes()), (7, 2));
        ledger.state.write().dimensions[1].state.current_live_bytes = 2;
        drop((source, root));
        assert_eq!(ledger.state.read().current_live_bytes, 0);
        assert_eq!(ledger.state.read().active_reservations, 0);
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
