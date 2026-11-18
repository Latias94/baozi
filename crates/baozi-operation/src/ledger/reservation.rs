use super::storage::{SharedStorage, WeakStorage};
use super::{LedgerCause, LedgerState, lock, release_positioned_locked};
use crate::OperationOwner;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, Weak};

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
    pub(super) owner: Option<SharedStorage<D>>,
    pub(super) retained_output: bool,
    retained_output_owner: Option<WeakStorage<D>>,
    pub(super) dimension: D,
    pub(super) dimension_position: usize,
    pub(super) bytes: u64,
    pub(super) active: bool,
    operation_owner: PhantomData<fn() -> O>,
}

impl<O, D> ReservationCore<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    pub(super) fn new(
        owner: Arc<Mutex<Option<LedgerState<D>>>>,
        dimension: D,
        dimension_position: usize,
        bytes: u64,
    ) -> Self {
        Self {
            owner: Some(owner),
            retained_output: false,
            retained_output_owner: None,
            dimension,
            dimension_position,
            bytes,
            active: true,
            operation_owner: PhantomData,
        }
    }

    pub(super) fn is_owned_by(&self, owner: &Arc<Mutex<Option<LedgerState<D>>>>) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|candidate| Arc::ptr_eq(candidate, owner))
            || self
                .retained_output_owner
                .as_ref()
                .is_some_and(|candidate| candidate.as_ptr() == Arc::as_ptr(owner))
    }

    pub(super) fn disarm_after_merge(&mut self) {
        self.active = false;
        self.bytes = 0;
        self.retained_output = false;
        self.owner = None;
        self.retained_output_owner = None;
    }

    fn release(&mut self) {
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
        let mut state = lock(owner);
        release_storage_positioned_locked(
            &mut state,
            self.dimension_position,
            self.bytes,
            self.retained_output,
        );
        self.active = false;
    }
}

fn release_storage_positioned_locked<D>(
    state: &mut LedgerState<D>,
    dimension_position: usize,
    bytes: u64,
    retained_output: bool,
) {
    if retained_output {
        state.retained_output_bytes -= bytes;
        state.retained_output_reservations -= 1;
        state.dimensions[dimension_position]
            .state
            .retained_output_bytes -= bytes;
    }
    release_positioned_locked(state, dimension_position, bytes);
}

fn retain_storage_positioned_locked<D: Copy>(
    state: &mut LedgerState<D>,
    dimension_position: usize,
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
    let dimension_bytes = state.dimensions[dimension_position]
        .state
        .retained_output_bytes
        .checked_add(bytes)
        .ok_or(LedgerCause::LiveReservationsRemain { bytes: u64::MAX })?;
    state.retained_output_bytes = retained_bytes;
    state.retained_output_reservations = count;
    state.dimensions[dimension_position]
        .state
        .retained_output_bytes = dimension_bytes;
    Ok(())
}

impl<O, D> Drop for ReservationCore<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    fn drop(&mut self) {
        self.release();
    }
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
            .field("bytes", &self.core.bytes)
            .field("active", &self.core.active)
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
        self.core.bytes
    }

    pub(crate) const fn dimension_position(&self) -> usize {
        self.core.dimension_position
    }

    pub(crate) const fn is_retained_output(&self) -> bool {
        self.core.retained_output
    }

    /// Transfers positioned attribution onto the original shared ledger without allocating.
    pub(crate) fn take_storage_owner(&mut self) -> RetainedStorageAttribution
    where
        D: Send + Sync + 'static,
    {
        RetainedStorageAttribution::take(&mut self.core)
    }

    /// Classifies an allocation-bound output owner without refunding live bytes.
    ///
    /// Host construction couples this reservation to its actual storage before exposing the owner.
    /// Output attribution accumulates in the existing dimension rows. The weak edge to that same
    /// ledger allocation supports exact rollback before publication without another shared header.
    /// Consuming completion seals admissions before retiring output attribution; actual payloads
    /// remain owned independently of the completed invocation.
    pub(crate) fn retain_for_output(&mut self) -> Result<(), LedgerCause<D>> {
        if self.core.retained_output {
            return Ok(());
        }
        let owner = self.core.owner.as_ref().ok_or(LedgerCause::OwnerMismatch)?;
        let mut state = lock(owner);
        retain_storage_positioned_locked(
            &mut state,
            self.core.dimension_position,
            self.core.bytes,
            self.core.active,
        )?;
        self.core.retained_output = true;
        self.core.retained_output_owner = Some(Arc::downgrade(owner));
        drop(state);
        drop(self.core.owner.take());
        Ok(())
    }
}
