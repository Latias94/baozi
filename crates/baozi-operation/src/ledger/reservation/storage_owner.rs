use crate::ledger::storage::{SharedStorage, StorageSlot, WeakStorage, lock_storage};
use crate::ledger::{LedgerCause, PublicationState};
use std::sync::Arc;

enum StorageEdge {
    Live(SharedStorage),
    RetainedOutput(WeakStorage),
    Empty,
}

/// The original ledger edge and positioned attribution, independent of producer labels.
#[must_use = "storage attribution must remain coupled to its physical owner"]
pub(crate) struct RetainedStorageAttribution {
    edge: StorageEdge,
    pub(in crate::ledger) dimension_position: usize,
    pub(in crate::ledger) storage_slot: StorageSlot,
    pub(in crate::ledger) bytes: u64,
}

impl RetainedStorageAttribution {
    pub(super) fn new(
        owner: SharedStorage,
        dimension_position: usize,
        storage_slot: StorageSlot,
        bytes: u64,
    ) -> Self {
        Self {
            edge: StorageEdge::Live(owner),
            dimension_position,
            storage_slot,
            bytes,
        }
    }

    pub(crate) const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(crate) const fn is_at(&self, dimension_position: usize) -> bool {
        self.dimension_position == dimension_position
    }

    pub(super) const fn is_active(&self) -> bool {
        !matches!(self.edge, StorageEdge::Empty)
    }

    pub(in crate::ledger) const fn is_retained_output(&self) -> bool {
        matches!(self.edge, StorageEdge::RetainedOutput(_))
    }

    pub(in crate::ledger) fn is_owned_by(&self, owner: &SharedStorage) -> bool {
        match &self.edge {
            StorageEdge::Live(candidate) => Arc::ptr_eq(candidate, owner),
            StorageEdge::RetainedOutput(candidate) => candidate.as_ptr() == Arc::as_ptr(owner),
            StorageEdge::Empty => false,
        }
    }

    pub(super) fn retain_for_output<D>(&mut self) -> Result<(), LedgerCause<D>> {
        let owner = match &self.edge {
            StorageEdge::Live(owner) => owner,
            StorageEdge::RetainedOutput(_) => return Ok(()),
            StorageEdge::Empty => return Err(LedgerCause::OwnerMismatch),
        };
        let mut state = lock_storage(owner);
        if !matches!(
            state.publication,
            PublicationState::Open | PublicationState::Closing
        ) {
            return Err(LedgerCause::OwnerMismatch);
        }
        let retained_bytes = state
            .retained_output_bytes
            .checked_add(self.bytes)
            .ok_or(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })?;
        let count = state
            .retained_output_reservations
            .checked_add(1)
            .ok_or(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })?;
        state.retained_output_bytes = retained_bytes;
        state.retained_output_reservations = count;
        let retained_owner = Arc::downgrade(owner);
        drop(state);
        self.edge = StorageEdge::RetainedOutput(retained_owner);
        Ok(())
    }

    pub(in crate::ledger) fn disarm_after_merge(&mut self) {
        self.bytes = 0;
        self.edge = StorageEdge::Empty;
    }

    pub(super) fn take(&mut self) -> Self {
        Self {
            edge: std::mem::replace(&mut self.edge, StorageEdge::Empty),
            dimension_position: self.dimension_position,
            storage_slot: self.storage_slot,
            bytes: self.bytes,
        }
    }
}

impl Drop for RetainedStorageAttribution {
    fn drop(&mut self) {
        let retained_owner;
        let mut state = match &self.edge {
            StorageEdge::Live(owner) => lock_storage(owner),
            StorageEdge::RetainedOutput(owner) => {
                let Some(upgraded) = owner.upgrade() else {
                    return;
                };
                retained_owner = upgraded;
                let mut state = lock_storage(&retained_owner);
                // Completion retires classified contributions under this same lock. An earlier
                // Weak upgrade can keep the retired state alive until this release acquires it.
                if state.publication == PublicationState::Published {
                    return;
                }
                state.retained_output_bytes -= self.bytes;
                state.retained_output_reservations -= 1;
                state
            }
            StorageEdge::Empty => return,
        };
        let index = self.storage_slot.index();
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
    use crate::ledger::{CounterClass, DimensionPolicy, Ledger, LedgerLimits, LiveReservation};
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
            let StorageEdge::RetainedOutput(owner) = &reservation.core.attribution.edge else {
                panic!("classified reservation must have a weak edge");
            };
            let upgraded = owner.upgrade().unwrap();
            ledger.seal_direct_output().unwrap();
            ledger.finish_direct_output(OUTPUT, OUTPUT).unwrap();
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
            let StorageEdge::RetainedOutput(owner) = &attribution.edge else {
                panic!("classified attribution must have a weak edge");
            };
            let upgraded = owner.upgrade().unwrap();
            let observed = Arc::downgrade(ledger.state.shared().unwrap());
            ledger.seal_direct_output().unwrap();
            ledger.finish_direct_output(OUTPUT, OUTPUT).unwrap();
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
                assert_eq!(state.rows[0].state.peak_live_bytes, bytes);
                assert_eq!(state.rows[1].state.current_live_bytes, bytes + 2);
                assert_eq!(state.rows[1].state.peak_live_bytes, bytes + 2);
            }
            assert_eq!(root.as_ref().unwrap().bytes(), bytes + 2);
            assert!(matches!(
                (&root.as_ref().unwrap().core.attribution.edge, root_retained),
                (StorageEdge::Live(_), false) | (StorageEdge::RetainedOutput(_), true)
            ));
            let attribution = source.1.as_ref().unwrap();
            assert!(matches!(attribution.edge, StorageEdge::Empty));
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
            assert!(matches!(
                (&attribution.edge, retained),
                (StorageEdge::Live(_), false) | (StorageEdge::RetainedOutput(_), true)
            ));
            assert!(matches!(
                root.as_ref().unwrap().core.attribution.edge,
                StorageEdge::RetainedOutput(_)
            ));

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
            let StorageEdge::Live(owner) = &reservation.core.attribution.edge else {
                panic!("fresh reservation must have a strong edge");
            };
            let original = Arc::downgrade(owner);
            assert_eq!(original.strong_count(), 3);
            assert_eq!(reservation.core.attribution.dimension_position, OUTPUT);
            if classify_before_transfer {
                reservation.retain_for_output().unwrap();
            }
            let attribution = reservation.take_storage_owner();
            assert!(attribution.is_at(OUTPUT));
            assert!(!attribution.is_at(attribution.storage_slot.index()));
            assert!(matches!(
                reservation.core.attribution.edge,
                StorageEdge::Empty
            ));
            let transferred_pointer = match (&attribution.edge, classify_before_transfer) {
                (StorageEdge::Live(owner), false) => Arc::as_ptr(owner),
                (StorageEdge::RetainedOutput(owner), true) => owner.as_ptr(),
                _ => panic!("transfer must preserve the original edge kind"),
            };
            assert_eq!(transferred_pointer, original.as_ptr());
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
    fn classification_preserves_owner_mismatch_and_aggregate_overflow_without_partial_updates() {
        let mut ledger = ledger();
        let mut typed = ledger.reserve(OUTPUT, 1).unwrap();
        let mut reservation = ledger.reserve(OUTPUT, 1).unwrap();
        let attribution = reservation.take_storage_owner();
        let owner = ledger.state.shared().unwrap();
        lock_storage(owner).publication = PublicationState::Published;
        assert_eq!(typed.retain_for_output(), Err(LedgerCause::OwnerMismatch));
        lock_storage(owner).publication = PublicationState::Open;
        for (retained_bytes, retained_count) in [(u64::MAX, 0), (0, u64::MAX)] {
            {
                let mut state = lock_storage(owner);
                state.retained_output_bytes = retained_bytes;
                state.retained_output_reservations = retained_count;
            }
            assert_eq!(
                typed.retain_for_output(),
                Err(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })
            );
            let mut state = lock_storage(owner);
            assert_eq!(state.current_live_bytes, 2);
            assert_eq!(state.active_reservations, 2);
            assert_eq!(state.retained_output_bytes, retained_bytes);
            assert_eq!(state.retained_output_reservations, retained_count);
            state.retained_output_bytes = 0;
            state.retained_output_reservations = 0;
        }
        assert!(matches!(typed.core.attribution.edge, StorageEdge::Live(_)));
        assert!(matches!(attribution.edge, StorageEdge::Live(_)));
        drop((attribution, typed));
        assert_eq!(ledger.state.read().current_live_bytes, 0);
        assert_eq!(ledger.state.read().active_reservations, 0);
    }
}
