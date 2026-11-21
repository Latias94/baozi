use crate::ledger::PublicationState;
use crate::ledger::storage::{SharedStorage, StorageSlot, WeakStorage, lock_storage};
use std::sync::{Arc, Weak};

/// The original ledger edge and positioned attribution, independent of producer labels.
#[must_use = "storage attribution must remain coupled to its physical owner"]
pub(crate) struct RetainedStorageAttribution {
    pub(super) owner: Option<SharedStorage>,
    pub(super) retained_output_owner: Option<WeakStorage>,
    pub(in crate::ledger) dimension_position: usize,
    pub(in crate::ledger) storage_slot: StorageSlot,
    pub(in crate::ledger) bytes: u64,
    pub(in crate::ledger) retained_output: bool,
    pub(in crate::ledger) active: bool,
}

impl RetainedStorageAttribution {
    pub(super) fn new(
        owner: SharedStorage,
        dimension_position: usize,
        storage_slot: StorageSlot,
        bytes: u64,
    ) -> Self {
        Self {
            owner: Some(owner),
            retained_output_owner: None,
            dimension_position,
            storage_slot,
            bytes,
            retained_output: false,
            active: true,
        }
    }

    pub(crate) const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(crate) const fn is_at(&self, dimension_position: usize) -> bool {
        self.dimension_position == dimension_position
    }

    pub(in crate::ledger) fn is_owned_by(&self, owner: &SharedStorage) -> bool {
        // The Arc or Weak keeps the allocation available for identity comparison.
        self.owner
            .as_ref()
            .is_some_and(|candidate| Arc::ptr_eq(candidate, owner))
            || self
                .retained_output_owner
                .as_ref()
                .is_some_and(|candidate| candidate.as_ptr() == Arc::as_ptr(owner))
    }

    pub(in crate::ledger) fn disarm_after_merge(&mut self) {
        self.active = false;
        self.bytes = 0;
        self.retained_output = false;
        self.owner = None;
        self.retained_output_owner = None;
    }

    pub(super) fn take(&mut self) -> Self {
        let attribution = Self {
            owner: self.owner.take(),
            retained_output_owner: self.retained_output_owner.take(),
            dimension_position: self.dimension_position,
            storage_slot: self.storage_slot,
            bytes: self.bytes,
            retained_output: self.retained_output,
            active: self.active,
        };
        self.active = false;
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
        let mut state = lock_storage(owner);
        let index = self.storage_slot.index();
        if self.retained_output {
            // Completion retires classified contributions under this same lock. An earlier Weak
            // upgrade can keep the retired state alive until this delayed release acquires it.
            if state.publication == PublicationState::Published {
                return;
            }
            state.retained_output_bytes -= self.bytes;
            state.retained_output_reservations -= 1;
            state.rows[index].state.retained_output_bytes -= self.bytes;
        }
        state.active_reservations = state.active_reservations.saturating_sub(1);
        state.current_live_bytes = state.current_live_bytes.saturating_sub(self.bytes);
        if let Some(entry) = state.rows.get_mut(index) {
            entry.state.current_live_bytes =
                entry.state.current_live_bytes.saturating_sub(self.bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OperationOwner;
    use crate::ledger::{
        CounterClass, DimensionPolicy, Ledger, LedgerCause, LedgerLimits, LiveReservation,
    };
    use crate::retained::RetainedStorage;
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    struct Owner;
    impl OperationOwner for Owner {}
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Dimension {
        Scratch,
        Work,
        Output,
    }

    const SCRATCH: usize = 0;
    const OUTPUT: usize = 2;

    fn ledger() -> Ledger<Owner, Dimension> {
        Ledger::try_new(
            LedgerLimits::new(
                4096,
                &[
                    (
                        Dimension::Scratch,
                        DimensionPolicy::reservable_bytes(0, 0, 4096),
                    ),
                    (Dimension::Work, DimensionPolicy::counter(0, 0)),
                    (
                        Dimension::Output,
                        DimensionPolicy::reservable_bytes(0, 0, 4096),
                    ),
                ],
            )
            .unwrap(),
        )
        .unwrap()
    }

    fn merge_retained(
        ledger: &mut Ledger<Owner, Dimension>,
        source: &mut RetainedStorageAttribution,
        root: &mut Option<LiveReservation<Owner, Dimension>>,
    ) -> Result<(), LedgerCause<Dimension>> {
        let (work, storage) = ledger.view().into_service()?;
        storage.merge_retained_into(work.rows(), source, root, OUTPUT)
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

    fn assert_retired_balances(owner: &SharedStorage, peak: u64) {
        let state = lock_storage(owner);
        assert_eq!(state.publication, PublicationState::Published);
        assert_eq!(state.current_live_bytes, 0);
        assert_eq!(state.active_reservations, 0);
        assert_eq!(state.retained_output_bytes, 0);
        assert_eq!(state.retained_output_reservations, 0);
        assert_eq!(state.peak_live_bytes, peak);
        for row in &state.rows {
            assert_eq!(row.state.current_live_bytes, 0);
            assert_eq!(row.state.retained_output_bytes, 0);
        }
    }

    #[test]
    fn retired_typed_reservation_release_with_upgraded_owner_is_inert() {
        for bytes in [0, 7] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(OUTPUT, bytes).unwrap();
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
                .attribution
                .retained_output_owner
                .as_ref()
                .unwrap()
                .upgrade()
                .unwrap();
            ledger.seal_direct_output().unwrap();
            ledger
                .finish_direct_output(Some(0), OUTPUT, OUTPUT)
                .unwrap();
            assert_retired_balances(&upgraded, bytes);
            drop(ledger);

            // The pinned edge lets the real typed Drop reach the already-retired state.
            let released = catch_unwind(AssertUnwindSafe(|| drop(reservation)));
            assert!(released.is_ok(), "retired typed release must not panic");
            assert_retired_balances(&upgraded, bytes);
        }
    }

    #[test]
    fn retired_storage_attribution_release_with_upgraded_owner_is_inert() {
        for bytes in [7, 0] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(OUTPUT, bytes).unwrap();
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
            let observed = Arc::downgrade(ledger.state.shared().unwrap());
            ledger.seal_direct_output().unwrap();
            ledger
                .finish_direct_output(Some(0), OUTPUT, OUTPUT)
                .unwrap();
            assert_retired_balances(&observed.upgrade().unwrap(), bytes);
            drop(ledger);

            let released = catch_unwind(AssertUnwindSafe(|| drop(attribution)));
            assert!(released.is_ok(), "retired storage release must not panic");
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
            let mut reservation = ledger.reserve(SCRATCH, bytes).unwrap();
            let mut root = ledger.reserve(OUTPUT, 2).unwrap();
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
            merge_retained(&mut ledger, source.1.as_mut().unwrap(), &mut root).unwrap();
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
                assert_eq!(state.rows[0].state.current_live_bytes, 0);
                assert_eq!(state.rows[0].state.retained_output_bytes, 0);
                assert_eq!(state.rows[0].state.peak_live_bytes, bytes);
                assert_eq!(state.rows[1].state.current_live_bytes, bytes + 2);
                assert_eq!(state.rows[1].state.peak_live_bytes, bytes + 2);
                assert_eq!(
                    state.rows[1].state.retained_output_bytes,
                    state.retained_output_bytes
                );
            }
            assert_eq!(root.as_ref().unwrap().bytes(), bytes + 2);
            assert_eq!(
                root.as_ref().unwrap().core.attribution.retained_output,
                root_retained
            );
            let attribution = source.1.as_ref().unwrap();
            assert!(!attribution.active);
            assert!(attribution.owner.is_none());
            assert!(attribution.retained_output_owner.is_none());
            assert_eq!(
                merge_retained(&mut ledger, source.1.as_mut().unwrap(), &mut root),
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
            assert_eq!(ledger.state.read().rows[0].state.peak_live_bytes, bytes);
            assert_eq!(ledger.state.read().rows[1].state.peak_live_bytes, bytes + 2);
        }
    }

    #[test]
    fn merge_denial_preserves_both_tokens_and_all_original_storage_rows() {
        for retained in [false, true] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(SCRATCH, 7).unwrap();
            let mut root = ledger.reserve(OUTPUT, 2).unwrap();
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
                .tighten_dimension_policy(OUTPUT, DimensionPolicy::reservable_bytes(0, 0, 8))
                .unwrap();
            let before = format!("{:?}", *ledger.state.read());
            assert_eq!(
                merge_retained(&mut ledger, source.1.as_mut().unwrap(), &mut root),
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
            assert!(attribution.active && root.as_ref().unwrap().core.attribution.active);
            assert_eq!(attribution.retained_output, retained);
            assert!(root.as_ref().unwrap().core.attribution.retained_output);

            let mut empty_root = None;
            assert_eq!(
                merge_retained(&mut ledger, source.1.as_mut().unwrap(), &mut empty_root),
                Err(LedgerCause::LimitExceeded {
                    class: CounterClass::Live,
                    dimension: Dimension::Output,
                    value: 9,
                    limit: 8,
                })
            );
            assert!(empty_root.is_none());
            assert_eq!(format!("{:?}", *ledger.state.read()), before);

            // Matching slots from different invocations still have distinct ledger owners.
            let mut other = Ledger::<Owner, u8>::try_new(
                LedgerLimits::new(
                    4096,
                    &[(0_u8, DimensionPolicy::reservable_bytes(0, 0, 4096))],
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
                merge_retained(&mut ledger, foreign.1.as_mut().unwrap(), &mut root),
                Err(LedgerCause::OwnerMismatch)
            );
            assert_eq!(format!("{:?}", *ledger.state.read()), before);
            assert_eq!(format!("{:?}", *other.state.read()), other_before);
            assert_eq!(foreign.1.as_ref().unwrap().bytes(), 1);

            ledger.state.write().rows[1].state.current_live_bytes = u64::MAX;
            let overflow_before = format!("{:?}", *ledger.state.read());
            assert_eq!(
                merge_retained(&mut ledger, source.1.as_mut().unwrap(), &mut root),
                Err(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension: Dimension::Output,
                })
            );
            assert_eq!(format!("{:?}", *ledger.state.read()), overflow_before);
            assert_eq!(source.1.as_ref().unwrap().bytes(), 7);
            assert_eq!(root.as_ref().unwrap().bytes(), 2);
            ledger.state.write().rows[1].state.current_live_bytes = 2;
            drop((source, root));
            assert_eq!(ledger.state.read().current_live_bytes, 0);
            assert_eq!(ledger.state.read().active_reservations, 0);
        }
    }

    #[test]
    fn storage_transfer_keeps_the_original_arc_positions_and_weak_rollback() {
        for (bytes, classify_before_transfer) in [(7, false), (7, true), (0, false), (0, true)] {
            let mut ledger = ledger();
            let mut reservation = ledger.reserve(OUTPUT, bytes).unwrap();
            let zero = ledger.reserve(SCRATCH, 0).unwrap();
            let original = Arc::downgrade(reservation.core.attribution.owner.as_ref().unwrap());
            assert_eq!(original.strong_count(), 3);
            assert_eq!(reservation.core.attribution.dimension_position, OUTPUT);
            if classify_before_transfer {
                reservation.retain_for_output().unwrap();
            }
            let attribution = reservation.take_storage_owner();
            assert!(attribution.is_at(OUTPUT));
            assert!(!attribution.is_at(attribution.storage_slot.index()));
            assert!(reservation.core.attribution.owner.is_none());
            assert!(reservation.core.attribution.retained_output_owner.is_none());
            assert!(!reservation.core.attribution.active);
            let transferred_pointer = if classify_before_transfer {
                attribution.retained_output_owner.as_ref().unwrap().as_ptr()
            } else {
                Arc::as_ptr(attribution.owner.as_ref().unwrap())
            };
            assert_eq!(transferred_pointer, original.as_ptr());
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
                ledger.dimension_state(OUTPUT).unwrap().current_live_bytes(),
                bytes
            );
            assert_eq!(
                ledger
                    .dimension_state(SCRATCH)
                    .unwrap()
                    .current_live_bytes(),
                0
            );
            drop(attribution);
            assert_eq!(ledger.state.read().current_live_bytes, 0);
            assert_eq!(ledger.state.read().active_reservations, 1);
            assert_eq!(
                ledger.dimension_state(OUTPUT).unwrap().current_live_bytes(),
                0
            );
            assert_eq!(ledger.state.read().peak_live_bytes, bytes);
            drop(zero);
            assert_eq!(ledger.state.read().active_reservations, 0);
        }
    }

    #[test]
    fn classification_preserves_owner_mismatch_and_overflow_without_partial_updates() {
        let mut ledger = ledger();
        let mut typed = ledger.reserve(OUTPUT, 1).unwrap();
        let mut reservation = ledger.reserve(OUTPUT, 1).unwrap();
        let attribution = reservation.take_storage_owner();
        let owner = ledger.state.shared().unwrap();
        lock_storage(owner).publication = PublicationState::Published;
        assert_eq!(typed.retain_for_output(), Err(LedgerCause::OwnerMismatch));
        {
            let mut state = lock_storage(owner);
            state.publication = PublicationState::Open;
            state.rows[1].state.retained_output_bytes = u64::MAX;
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
            assert_eq!(state.rows[1].state.retained_output_bytes, u64::MAX);
            state.rows[1].state.retained_output_bytes = 0;
        }
        assert!(attribution.owner.is_some());
        assert!(!attribution.retained_output);
        drop((attribution, typed));
        assert_eq!(ledger.state.read().current_live_bytes, 0);
        assert_eq!(ledger.state.read().active_reservations, 0);
    }
}
