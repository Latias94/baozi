//! Direct execution and admitted typed storage over one original operation.

use std::fmt;
use std::marker::PhantomData;

use crate::capacity::{CapacityPlan, CapacityPlanError};
use crate::control::{ControlCause, OperationControl, ProgressPhase, ProgressUnit};
use crate::coordinator::FinalProgress;
use crate::ledger::{DimensionPolicy, LedgerCause, LiveReservation};
use crate::owner::OperationOwner;
use crate::retained::{FinalizationContainmentError, PhysicalStorageAccount, RetainedWriterError};

mod direct;
mod execution;
mod output;
mod terminal;
mod validation;

pub use direct::{DirectStoreFinished, DirectStoreOperation};
pub use execution::{
    StoreActionExecution, StoreExtensionResult, StoreFailureStorage, StoreImporterBoundary,
    StoreInvocation, StoreInvocationError, StoreInvocationServices, StoreOrdinaryStorage,
    StoreOutputExecution, StoreOutputStorageBuildControl,
};
pub use output::{StoreExecutionPolicy, StoreOutputOrigin, StoreOutputStorageBuildError};
pub use terminal::{StorePreparationFailure, StorePreparationFailureClass, StoreTerminalCause};
use validation::map_writer_error;
pub use validation::{StoreRuntimeError, StoreWorkError};

/// Actual work roles for sharing a retained account or typed allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainedStoreSharePlan {
    clone_dimension: usize,
    retained_handle_dimension: usize,
}

impl RetainedStoreSharePlan {
    /// Selects the original ledger dimensions charged by actual handle sharing.
    pub const fn new(clone_dimension: usize, retained_handle_dimension: usize) -> Self {
        Self {
            clone_dimension,
            retained_handle_dimension,
        }
    }

    const fn into_raw(self) -> crate::retained::RetainedHandleSharePlan {
        crate::retained::RetainedHandleSharePlan::new(
            self.clone_dimension,
            self.retained_handle_dimension,
        )
    }
}

/// A concrete store plan is invalid before accounting or allocator entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StorePlanError {
    Capacity(CapacityPlanError),
    SizeOverflow,
    InvalidStorageShape,
}

impl fmt::Display for StorePlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capacity(cause) => write!(formatter, "invalid retained capacity plan: {cause}"),
            Self::SizeOverflow => formatter.write_str("retained store size calculation overflowed"),
            Self::InvalidStorageShape => {
                formatter.write_str("retained storage shape is inconsistent")
            }
        }
    }
}

impl std::error::Error for StorePlanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Capacity(cause) => Some(cause),
            _ => None,
        }
    }
}

impl From<CapacityPlanError> for StorePlanError {
    fn from(error: CapacityPlanError) -> Self {
        Self::Capacity(error)
    }
}

/// Opaque live-storage reservation owned by the concrete retained-store protocol.
///
/// The raw ledger token remains private. Producers can only return this capability to the
/// invocation that created it for owner validation, resizing, or RAII release.
#[must_use = "dropping a retained-store reservation releases its live-byte accounting"]
pub struct RetainedStoreReservation<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    raw: LiveReservation<O, D>,
    physical: Option<crate::retained::RetainedStorageLease>,
}

/// Borrowed positional storage observation on the original invocation.
#[derive(Clone, Copy)]
pub struct StoreStorageObservation<'op, D> {
    raw: crate::ledger::LedgerStorageObservation<'op, D>,
}

impl<'op, D: Copy + fmt::Debug + Send + Sync + 'static> StoreStorageObservation<'op, D> {
    /// Returns the issuing dimension's logical live bytes within this execution region.
    pub fn live_bytes<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
        &self,
        context: &StoreInvocation<'op, O, PP, U, D>,
    ) -> u64 {
        context.observation_live_bytes(self.raw)
    }
}

impl<O: OperationOwner, D: Copy> RetainedStoreReservation<O, D> {
    fn live(raw: LiveReservation<O, D>) -> Self {
        Self {
            raw,
            physical: None,
        }
    }

    /// Registers actual retained output without ending either storage lifetime.
    pub fn prepare_retained_output(&mut self) -> Result<(), StoreRuntimeError<D>> {
        if self.raw.bytes() != 0 && self.physical.is_none() {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        }
        self.raw
            .retain_for_output()
            .map_err(StoreRuntimeError::Ledger)
    }

    /// Releases the payload before either physical or operation accounting.
    pub fn release_storage<T>(mut self, value: T) {
        if let Some(physical) = self.physical.take() {
            if !crate::retained::release_owned_storage(physical, value) {
                std::mem::forget(self);
            }
        } else {
            drop(value);
        }
    }

    /// Binds pre-admitted backing storage without allocating another owner header.
    ///
    /// Trusted adapters must consume the same qualified capacity plans used for this admission.
    pub fn bind_storage<T>(
        mut self,
        value: T,
    ) -> Result<crate::retained::RetainedStorage<T>, StoreRuntimeError<D>>
    where
        D: Send + Sync + 'static,
    {
        let physical = self
            .physical
            .take()
            .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
        let storage = physical.bind(value);
        Ok(storage.with_attribution(self.raw.take_storage_owner()))
    }
}

impl<O: OperationOwner, D: Copy> Drop for RetainedStoreReservation<O, D> {
    fn drop(&mut self) {
        // A bare pre-allocation capability is not proof that an allocated payload was destroyed.
        // Adapters resolve it with `release_storage`, including a verified empty rollback.
        if let Some(physical) = &self.physical {
            // RetainedStorageLease conservatively retains an unresolved physical admission.
            // Keep operation attribution as well rather than reporting an optimistic refund.
            self.raw.retain_fail_closed_in_place();
            physical.record_unresolved();
        }
    }
}

/// Narrow scalar view of one producer-owned accounting dimension.
///
/// Publication counters, high-water marks, raw policy, and ledger ownership remain private.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainedStoreDimensionState {
    attempted: u64,
    consumed: u64,
    live_bytes: u64,
}

impl RetainedStoreDimensionState {
    /// Returns non-refundable work admitted before producer actions began.
    pub const fn attempted(self) -> u64 {
        self.attempted
    }

    /// Returns the physically completed or observed work prefix.
    pub const fn consumed(self) -> u64 {
        self.consumed
    }

    /// Returns bytes currently retained in this dimension.
    pub const fn live_bytes(self) -> u64 {
        self.live_bytes
    }
}

/// Failure while atomically preparing a retained store publication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StorePrepareError {
    /// Final eligibility failed closed; no prepared publication or fallback owner was produced.
    FinalizationContainment(FinalizationContainmentError),
}

impl fmt::Display for StorePrepareError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FinalizationContainment(cause) => cause.fmt(formatter),
        }
    }
}

impl std::error::Error for StorePrepareError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::FinalizationContainment(cause) => Some(cause),
        }
    }
}

#[cfg(test)]
mod tests;
