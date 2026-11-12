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
    StoreInvocation, StoreInvocationError, StoreInvocationLayout, StoreInvocationServices,
    StoreOrdinaryStorage, StoreOutputExecution, StoreOutputStorageBuildControl,
};
pub use output::{StoreExecutionPolicy, StoreOutputOrigin, StoreOutputStorageBuildError};
pub use terminal::{StorePreparationFailure, StorePreparationFailureClass, StoreTerminalCause};
use validation::map_writer_error;
pub use validation::{StoreRuntimeError, StoreWorkError};

/// Actual work roles for sharing a retained account or typed allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainedStoreSharePlan<D> {
    clone_dimension: D,
    retained_handle_dimension: D,
}

impl<D: Copy + PartialEq> RetainedStoreSharePlan<D> {
    /// Selects the original ledger dimensions charged by actual handle sharing.
    pub const fn new(clone_dimension: D, retained_handle_dimension: D) -> Self {
        Self {
            clone_dimension,
            retained_handle_dimension,
        }
    }

    const fn into_raw(self) -> crate::retained::RetainedHandleSharePlan<D> {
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
/// checkpoint that created it for owner validation, resizing, transition, or RAII release.
#[must_use = "dropping a retained-store reservation releases its live-byte accounting"]
pub struct RetainedStoreReservation<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    raw: LiveReservation<O, P, D>,
    physical: Option<crate::retained::RetainedStorageLease>,
}

/// Borrowed storage observation without work, control or reservation authority.
///
/// Logical live bytes are separate from physical retained storage. This view borrows the
/// invocation, cannot cross threads and owns no `Arc` or `Weak` allocation header.
///
/// ```
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::DirectStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn observe<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     operation: &mut DirectStoreOperation<O, P, U, u8, u8>, dimension: u8,
/// ) -> Result<u64, StoreInvocationError<u8>> {
///     operation.with_exclusive_execution(|context| {
///         let observation = context.storage_observation(dimension)?;
///         Ok(observation.live_bytes(&context))
///     })
/// }
/// ```
///
/// ```compile_fail
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::DirectStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn outlive<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     operation: &mut DirectStoreOperation<O, P, U, u8, u8>, dimension: u8,
/// ) {
///     let _ = operation.with_exclusive_execution::<_, StoreInvocationError<u8>>(|context| {
///         context.storage_observation(dimension)
///     });
/// }
/// ```
///
/// ```compile_fail,E0277
/// use baozi_operation::__retained_store_integration::authority::StoreStorageObservation;
/// fn cross_thread(observation: StoreStorageObservation<'_, u8, u8>) {
///     std::thread::scope(|threads| {
///         threads.spawn(move || std::hint::black_box(observation));
///     });
/// }
/// ```
///
/// ```compile_fail,E0277
/// use baozi_operation::__retained_store_integration::authority::StoreStorageObservation;
/// fn require_sync<T: Sync>() {}
/// require_sync::<StoreStorageObservation<'static, u8, u8>>();
/// ```
///
/// An observation cannot read another invocation's current storage:
///
/// ```compile_fail
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::DirectStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn foreign_context<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     first: &mut DirectStoreOperation<O, P, U, u8, u8>,
///     second: &mut DirectStoreOperation<O, P, U, u8, u8>,
///     dimension: u8,
/// ) -> Result<u64, StoreInvocationError<u8>> {
///     first.with_exclusive_execution(|context| {
///         let observation = context.storage_observation(dimension)?;
///         second.with_exclusive_execution(|other| Ok(observation.live_bytes(&other)))
///     })
/// }
/// ```
#[derive(Clone, Copy)]
pub struct StoreStorageObservation<'op, P, D> {
    raw: crate::ledger::LedgerStorageObservation<'op, P, D>,
}

impl<
    'op,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> StoreStorageObservation<'op, P, D>
{
    /// Returns the issuing dimension's logical live bytes within this execution region.
    pub fn live_bytes<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
        &self,
        context: &StoreInvocation<'op, O, PP, U, P, D>,
    ) -> u64 {
        context.observation_live_bytes(self.raw)
    }
}

impl<O: OperationOwner, P: Copy + Ord, D: Copy + Ord> RetainedStoreReservation<O, P, D> {
    fn live(raw: LiveReservation<O, P, D>) -> Self {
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
        P: Send + Sync + 'static,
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

impl<O: OperationOwner, P: Copy + Ord, D: Copy + Ord> Drop for RetainedStoreReservation<O, P, D> {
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
