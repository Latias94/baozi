use super::{
    LedgerState, OperationOwner, ReservationCore, release_storage_positioned_locked,
    retain_storage_positioned_locked,
};
use crate::ledger::storage::lock_storage;
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

/// A label-independent failure while classifying an allocation-bound output owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetainedStorageAttributionError {
    /// The reservation is inactive or its original ledger cannot accept output attribution.
    OwnerMismatch,
    /// Retained byte or reservation counts cannot represent the classification.
    Overflow,
}

impl fmt::Display for RetainedStorageAttributionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::OwnerMismatch => "retained storage attribution owner mismatch",
            Self::Overflow => "retained storage attribution overflow",
        })
    }
}

impl std::error::Error for RetainedStorageAttributionError {}

trait StorageAttributionOwner: Send + Sync + std::panic::RefUnwindSafe {
    fn retain_for_output(
        &self,
        phase_position: usize,
        dimension_position: usize,
        bytes: u64,
        active: bool,
    ) -> Result<(), RetainedStorageAttributionError>;

    fn release(
        &self,
        phase_position: usize,
        dimension_position: usize,
        bytes: u64,
        retained_output: bool,
    );
}

impl<P, D> StorageAttributionOwner for Mutex<Option<LedgerState<P, D>>>
where
    P: Copy + Ord + Send + Sync + 'static,
    D: Copy + Ord + Send + Sync + 'static,
{
    fn retain_for_output(
        &self,
        phase_position: usize,
        dimension_position: usize,
        bytes: u64,
        active: bool,
    ) -> Result<(), RetainedStorageAttributionError> {
        retain_storage_positioned_locked(
            &mut lock_storage(self),
            phase_position,
            dimension_position,
            bytes,
            active,
        )
    }

    fn release(
        &self,
        phase_position: usize,
        dimension_position: usize,
        bytes: u64,
        retained_output: bool,
    ) {
        release_storage_positioned_locked(
            &mut lock_storage(self),
            phase_position,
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
    phase_position: usize,
    dimension_position: usize,
    bytes: u64,
    retained_output: bool,
    active: bool,
}

impl RetainedStorageAttribution {
    pub(super) fn take<O, P, D>(core: &mut ReservationCore<O, P, D>) -> Self
    where
        O: OperationOwner,
        P: Copy + Ord + Send + Sync + 'static,
        D: Copy + Ord + Send + Sync + 'static,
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
            phase_position: core.phase_position,
            dimension_position: core.dimension_position,
            bytes: core.bytes,
            retained_output: core.retained_output,
            active: core.active,
        };
        core.active = false;
        attribution
    }

    pub(crate) fn retain_for_output(&mut self) -> Result<(), RetainedStorageAttributionError> {
        if self.retained_output {
            return Ok(());
        }
        let owner = self
            .owner
            .as_ref()
            .ok_or(RetainedStorageAttributionError::OwnerMismatch)?;
        owner.retain_for_output(
            self.phase_position,
            self.dimension_position,
            self.bytes,
            self.active,
        )?;
        self.retained_output = true;
        self.retained_output_owner = Some(Arc::downgrade(owner));
        drop(self.owner.take());
        Ok(())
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
        owner.release(
            self.phase_position,
            self.dimension_position,
            self.bytes,
            self.retained_output,
        );
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{DimensionPolicy, Ledger, LedgerCause, LedgerLimits, PublicationState};

    struct Owner;
    impl OperationOwner for Owner {}

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Phase {
        Build,
        Finish,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Dimension {
        Scratch,
        Output,
    }

    fn ledger() -> Ledger<Owner, Phase, Dimension> {
        Ledger::try_new(
            LedgerLimits::new(
                4096,
                [Dimension::Scratch, Dimension::Output]
                    .map(|dimension| (dimension, DimensionPolicy::reservable_bytes(0, 0, 0, 4096))),
            )
            .unwrap(),
            &[Phase::Build, Phase::Finish],
        )
        .unwrap()
    }

    #[test]
    fn storage_transfer_keeps_the_original_arc_positions_and_weak_rollback() {
        for (bytes, classify_before_transfer) in [(7, false), (7, true), (0, false), (0, true)] {
            let mut ledger = ledger();
            let mut reservation = ledger
                .reserve(Phase::Finish, Dimension::Output, bytes)
                .unwrap();
            let zero = ledger.reserve(Phase::Build, Dimension::Scratch, 0).unwrap();
            let original = Arc::downgrade(reservation.core.owner.as_ref().unwrap());
            assert_eq!(original.strong_count(), 3);
            assert_eq!(reservation.core.phase_position, 1);
            assert_eq!(reservation.core.dimension_position, 1);
            if classify_before_transfer {
                reservation.retain_for_output().unwrap();
            }

            let mut attribution = reservation.take_storage_owner();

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
            attribution.retain_for_output().unwrap();
            attribution.retain_for_output().unwrap();
            assert!(attribution.owner.is_none());
            assert_eq!(original.strong_count(), 2);
            drop(reservation);
            let snapshot = ledger.try_snapshot().unwrap();
            assert_eq!(snapshot.current_live_bytes(), bytes);
            assert_eq!(snapshot.active_reservations(), 2);
            assert_eq!(
                snapshot
                    .dimension(Dimension::Output)
                    .unwrap()
                    .current_live_bytes(),
                bytes
            );
            assert_eq!(
                snapshot
                    .dimension(Dimension::Scratch)
                    .unwrap()
                    .current_live_bytes(),
                0
            );
            assert_eq!(
                snapshot.phase(Phase::Finish).unwrap().current_live_bytes(),
                bytes
            );
            assert_eq!(
                snapshot.phase(Phase::Build).unwrap().current_live_bytes(),
                0
            );

            drop(attribution);

            let snapshot = ledger.try_snapshot().unwrap();
            assert_eq!(snapshot.current_live_bytes(), 0);
            assert_eq!(snapshot.active_reservations(), 1);
            assert_eq!(
                snapshot
                    .dimension(Dimension::Output)
                    .unwrap()
                    .current_live_bytes(),
                0
            );
            assert_eq!(
                snapshot.phase(Phase::Finish).unwrap().current_live_bytes(),
                0
            );
            drop(zero);
            let snapshot = ledger.try_snapshot().unwrap();
            assert_eq!(snapshot.active_reservations(), 0);
        }
    }

    #[test]
    fn classification_preserves_owner_mismatch_and_overflow_without_partial_updates() {
        let mut ledger = ledger();
        let mut typed = ledger.reserve(Phase::Finish, Dimension::Output, 1).unwrap();
        let mut reservation = ledger.reserve(Phase::Finish, Dimension::Output, 1).unwrap();
        let phase_position = reservation.core.phase_position;
        let dimension_position = reservation.core.dimension_position;
        let mut attribution = reservation.take_storage_owner();
        let owner = ledger.state.shared().unwrap();
        lock_storage(owner).publication = PublicationState::Published;

        assert_eq!(typed.retain_for_output(), Err(LedgerCause::OwnerMismatch));
        assert_eq!(
            attribution.retain_for_output(),
            Err(RetainedStorageAttributionError::OwnerMismatch)
        );
        {
            let mut state = lock_storage(owner);
            state.publication = PublicationState::Open;
            state.phase_states[phase_position].retained_output_bytes = u64::MAX;
        }
        assert_eq!(
            typed.retain_for_output(),
            Err(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })
        );
        assert_eq!(
            attribution.retain_for_output(),
            Err(RetainedStorageAttributionError::Overflow)
        );
        {
            let mut state = lock_storage(owner);
            assert_eq!(state.current_live_bytes, 2);
            assert_eq!(state.active_reservations, 2);
            assert_eq!(state.retained_output_bytes, 0);
            assert_eq!(state.retained_output_reservations, 0);
            assert_eq!(
                state.dimensions[dimension_position]
                    .state
                    .retained_output_bytes,
                0
            );
            assert_eq!(
                state.phase_states[phase_position].retained_output_bytes,
                u64::MAX
            );
            state.phase_states[phase_position].retained_output_bytes = 0;
        }
        assert!(attribution.owner.is_some());
        assert!(!attribution.retained_output);
        drop(attribution);
        drop(typed);
        let snapshot = ledger.try_snapshot().unwrap();
        assert_eq!(snapshot.current_live_bytes(), 0);
        assert_eq!(snapshot.active_reservations(), 0);
    }
}
