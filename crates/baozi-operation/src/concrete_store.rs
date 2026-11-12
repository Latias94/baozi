//! Direct execution and admitted typed storage over one original operation.

use std::fmt;
use std::marker::PhantomData;

use crate::capacity::{CapacityPlan, CapacityPlanError};
use crate::control::{ControlCause, OperationControl, ProgressPhase, ProgressUnit};
use crate::coordinator::FinalProgress;
use crate::ledger::{DimensionPolicy, LedgerCause, LiveReservation};
use crate::owner::OperationOwner;
use crate::retained::{PhysicalStorageAccount, RetainedWriterError};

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

    /// Releases host-owned storage before either physical or operation accounting.
    /// Arbitrary payload destructor containment is not part of this integration contract.
    pub fn release_storage<T>(mut self, value: T) {
        if let Some(physical) = self.physical.take() {
            crate::retained::release_owned_storage(physical, value);
        } else {
            drop(value);
        }
    }

    /// Binds pre-admitted backing storage without allocating another owner header.
    ///
    /// Trusted adapters must consume the same qualified capacity plans used for this admission.
    /// Payloads are Baozi's concrete storage fields; owning plugin values and destructor quarantine
    /// are outside this internal adapter contract.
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
        // The closed adapter's partial payload has ended before this unused admission.
        // Physical rollback precedes the raw operation reservation's field destruction.
        drop(self.physical.take());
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

/// The original local cause when an operation cannot complete its output or terminal snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreCompletionError<D> {
    PublicationIdExhausted,
    Ledger(LedgerCause<D>),
}

impl<D: fmt::Debug> fmt::Display for StoreCompletionError<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PublicationIdExhausted => {
                formatter.write_str("retained publication identity space is exhausted")
            }
            Self::Ledger(cause) => cause.fmt(formatter),
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for StoreCompletionError<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PublicationIdExhausted => None,
            Self::Ledger(cause) => Some(cause),
        }
    }
}

#[cfg(test)]
mod tests;
