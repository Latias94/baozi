use super::storage::{SharedStorage, StorageSlot};
use super::{LedgerCause, LedgerState, lock};
use crate::OperationOwner;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

mod storage_owner;
pub(crate) use storage_owner::RetainedStorageAttribution;

/// A linear byte reservation on the original numeric owner.
#[must_use = "dropping a reservation releases its live byte capacity"]
pub struct LiveReservation<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    pub(super) core: ReservationCore<O, D>,
}

pub(super) struct ReservationCore<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    pub(super) attribution: RetainedStorageAttribution,
    pub(super) dimension: D,
    operation_owner: PhantomData<fn() -> O>,
}

impl<O, D> ReservationCore<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    pub(super) fn new(
        owner: SharedStorage,
        dimension: D,
        dimension_position: usize,
        storage_slot: StorageSlot,
        bytes: u64,
    ) -> Self {
        Self {
            attribution: RetainedStorageAttribution::new(
                owner,
                dimension_position,
                storage_slot,
                bytes,
            ),
            dimension,
            operation_owner: PhantomData,
        }
    }
}

fn retain_storage_positioned_locked<D>(
    state: &mut LedgerState,
    storage_slot: StorageSlot,
    bytes: u64,
    active: bool,
) -> Result<(), LedgerCause<D>> {
    if !active
        || !matches!(
            state.publication,
            super::PublicationState::Open | super::PublicationState::Closing
        )
    {
        return Err(LedgerCause::OwnerMismatch);
    }
    let retained_bytes = state
        .retained_output_bytes
        .checked_add(bytes)
        .ok_or(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })?;
    let count = state
        .retained_output_reservations
        .checked_add(1)
        .ok_or(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })?;
    let row = &mut state.rows[storage_slot.index()].state;
    let dimension_bytes = row
        .retained_output_bytes
        .checked_add(bytes)
        .ok_or(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })?;
    row.retained_output_bytes = dimension_bytes;
    state.retained_output_bytes = retained_bytes;
    state.retained_output_reservations = count;
    Ok(())
}

impl<O, D> fmt::Debug for LiveReservation<O, D>
where
    O: OperationOwner,
    D: Copy + fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveReservation")
            .field("dimension", &self.core.dimension)
            .field("bytes", &self.core.attribution.bytes)
            .field("active", &self.core.attribution.active)
            .finish_non_exhaustive()
    }
}

impl<O, D> LiveReservation<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    /// Returns the live bytes owned by this token.
    pub(crate) const fn bytes(&self) -> u64 {
        self.core.attribution.bytes
    }

    /// Transfers positioned attribution onto the original shared ledger without allocating.
    pub(crate) fn take_storage_owner(&mut self) -> RetainedStorageAttribution {
        self.core.attribution.take()
    }

    /// Classifies an allocation-bound output owner without refunding live bytes.
    ///
    /// Host construction couples this reservation to its actual storage before exposing the owner.
    /// Output attribution accumulates in the existing dimension rows. The weak edge to that same
    /// ledger allocation supports exact rollback before publication without another shared header.
    /// Consuming completion seals admissions before retiring output attribution; actual payloads
    /// remain owned independently of the completed invocation.
    pub(crate) fn retain_for_output(&mut self) -> Result<(), LedgerCause<D>> {
        let attribution = &mut self.core.attribution;
        if attribution.retained_output {
            return Ok(());
        }
        let owner = attribution
            .owner
            .as_ref()
            .ok_or(LedgerCause::OwnerMismatch)?;
        let mut state = lock(owner);
        retain_storage_positioned_locked(
            &mut state,
            attribution.storage_slot,
            attribution.bytes,
            attribution.active,
        )?;
        attribution.retained_output = true;
        attribution.retained_output_owner = Some(Arc::downgrade(owner));
        drop(state);
        drop(attribution.owner.take());
        Ok(())
    }
}
