//! Direct execution and admitted typed storage over one original operation.

use std::fmt;
use std::marker::PhantomData;

use crate::capacity::{CapacityPlan, CapacityPlanError};
use crate::control::{ControlCause, OperationControl, ProgressPhase, ProgressUnit};
use crate::coordinator::FinalProgress;
pub use crate::ledger::StoreResourceUsage;
use crate::ledger::{DimensionPolicy, LedgerCause, LiveReservation};
use crate::owner::OperationOwner;

mod direct;
mod execution;
mod output;
mod terminal;
mod validation;

pub use direct::{DirectStoreFinished, DirectStoreOperation};
pub use execution::{
    SharedOutputStorage, StoreActionExecution, StoreBuiltOutput, StoreExtensionResult,
    StoreFailureStorage, StoreImporterBoundary, StoreInvocation, StoreInvocationError,
    StoreInvocationServices, StoreOrdinaryStorage, StoreOutputExecution, StoreOutputStorage,
    StoreOutputStorageBuildControl,
};
pub use output::{StoreExecutionPolicy, StoreOutputOrigin, StoreOutputStorageBuildError};
pub use terminal::{StorePreparationFailure, StorePreparationFailureClass, StoreTerminalCause};
pub use validation::{StoreRuntimeError, StoreWorkError};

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
/// Closed host adapters keep unbound allocations local until binding; unused admissions roll back.
#[must_use = "dropping a retained-store reservation releases its live-byte accounting"]
pub struct RetainedStoreReservation<O, D>
where
    O: OperationOwner,
    D: Copy,
{
    raw: LiveReservation<O, D>,
    capacity_ceiling: Option<u64>,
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
            capacity_ceiling: None,
        }
    }

    fn admitted(raw: LiveReservation<O, D>, bytes: u64) -> Self {
        Self {
            raw,
            capacity_ceiling: Some(bytes),
        }
    }

    /// Destroys actual host-owned backing before releasing its original reservation.
    pub fn release_storage<T>(self, value: T) {
        drop(value);
        drop(self);
    }

    /// Couples the already-admitted inline payload to its original reservation.
    /// This handoff performs no allocation and cannot fail.
    pub fn bind_storage<T>(mut self, value: T) -> crate::retained::RetainedStorage<T>
    where
        D: Send + Sync + 'static,
    {
        crate::retained::RetainedStorage::new(value, Some(self.raw.take_storage_owner()))
    }

    /// Keeps independently admitted output intact until its owning host completes the operation.
    /// The host unwraps the ordinary value only after accepted consuming completion.
    pub fn bind_output_storage<T>(mut self, value: T) -> StoreBuiltOutput<T>
    where
        D: Send + Sync + 'static,
    {
        StoreBuiltOutput::new(value, Some(self.raw.take_storage_owner()))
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

/// The original local cause when an operation cannot complete its output or resource usage.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreCompletionError<D> {
    Ledger(LedgerCause<D>),
}

impl<D: fmt::Debug> fmt::Display for StoreCompletionError<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ledger(cause) => cause.fmt(formatter),
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for StoreCompletionError<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ledger(cause) => Some(cause),
        }
    }
}

#[cfg(test)]
mod tests;
