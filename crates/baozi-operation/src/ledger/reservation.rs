use super::LedgerCause;
use super::storage::{SharedStorage, StorageSlot};
use crate::OperationOwner;
use std::fmt;
use std::marker::PhantomData;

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
            .field("active", &self.core.attribution.is_active())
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
    /// The ledger header tracks output attribution for the invocation. The weak edge to the same
    /// ledger allocation supports exact rollback before publication without another shared header.
    /// Consuming completion seals admissions before retiring output attribution; actual payloads
    /// remain owned independently of the completed invocation.
    pub(crate) fn retain_for_output(&mut self) -> Result<(), LedgerCause<D>> {
        self.core.attribution.retain_for_output()
    }
}
