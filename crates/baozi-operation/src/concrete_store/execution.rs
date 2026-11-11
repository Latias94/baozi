//! Concrete execution views for trusted import and geometry adapters.

use super::*;
mod exclusive;
use crate::retained::{ExecutionError, ExecutionOrdinaryStorage};
pub use exclusive::{
    StoreActionExecution, StoreExtensionResult, StoreFailureStorage, StoreImporterBoundary,
    StoreInvocation, StoreInvocationLayout, StoreInvocationServices, StoreOutputExecution,
    StoreOutputStorageBuildControl,
};
pub(super) use exclusive::{
    execute_store_action_parts, execute_store_output_parts, execute_store_parts,
};

/// Ordinary storage and real poll authority, borrowing no numeric work or progress state.
pub struct StoreOrdinaryStorage<'b, 'op: 'b, O, PP, U, P = StorePhaseKey, D = StoreDimensionKey> {
    raw: &'b mut ExecutionOrdinaryStorage<'op, O, P, PP, U, D>,
}

/// Runtime failures used by host service and action boundaries.
pub type StoreInvocationError<P = StorePhaseKey, D = StoreDimensionKey> = StoreRuntimeError<P, D>;

pub(super) fn map_execution_error<P, D>(cause: ExecutionError<D>) -> StoreRuntimeError<P, D> {
    match cause {
        ExecutionError::Control(cause) => StoreRuntimeError::Control(cause),
        ExecutionError::Ledger(cause) => StoreRuntimeError::Ledger(cause),
        ExecutionError::Stopped => StoreRuntimeError::FallbackOnly,
    }
}

fn resize_store_reservation<
    O: OperationOwner,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
>(
    storage: &crate::ledger::ExclusiveStorage<'_, O, P, D>,
    failure: &std::cell::Cell<Option<crate::retained::PreparationFailureCode>>,
    reservation: &mut RetainedStoreReservation<O, P, D>,
    bytes: u64,
) -> Result<(), StoreRuntimeError<P, D>> {
    if reservation
        .physical
        .as_ref()
        .is_some_and(|lease| bytes > lease.admitted_bytes())
    {
        crate::retained::record_terminal_cause_with_precedence(
            failure,
            crate::retained::PreparationFailureCode::ledger(),
        );
        return Err(StoreRuntimeError::ConstructionInvariantUnverified);
    }
    storage
        .resize(&mut reservation.raw, bytes)
        .map_err(|cause| {
            crate::retained::record_terminal_cause_with_precedence(
                failure,
                crate::retained::PreparationFailureCode::ledger(),
            );
            StoreRuntimeError::Ledger(cause)
        })?;
    if let Some(physical) = &mut reservation.physical {
        physical
            .shrink_to(bytes)
            .map_err(|cause| map_writer_error(&RetainedWriterError::Physical(cause)))?;
    }
    Ok(())
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> StoreOrdinaryStorage<'_, 'op, O, PP, U, P, D>
{
    /// Shortens only storage/poll fields for a local compound service.
    pub fn reborrow(&mut self) -> StoreOrdinaryStorage<'_, 'op, O, PP, U, P, D> {
        StoreOrdinaryStorage {
            raw: &mut *self.raw,
        }
    }
    /// Uses this invocation's actual ordinary checkpoint without delivering progress.
    pub fn checkpoint(&mut self) -> Result<(), StoreRuntimeError<P, D>> {
        self.raw.checkpoint().map_err(map_execution_error)
    }
    /// Ordinary live capacity; no retained physical lease or Internal share work.
    pub fn reserve(
        &mut self,
        phase: P,
        dimension: D,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, P, D>, StoreRuntimeError<P, D>> {
        self.raw
            .storage
            .validate_labels(phase, dimension)
            .map_err(|cause| {
                crate::retained::record_terminal_cause_with_precedence(
                    self.raw.failure,
                    crate::retained::PreparationFailureCode::ledger(),
                );
                StoreRuntimeError::Ledger(cause)
            })?;
        self.raw
            .reserve(phase, dimension, bytes)
            .map(RetainedStoreReservation::live)
            .map_err(map_execution_error)
    }
    /// Reconciles real capacity without adding a poll or permitting stopped body execution.
    pub fn resize(
        &self,
        reservation: &mut RetainedStoreReservation<O, P, D>,
        bytes: u64,
    ) -> Result<(), StoreRuntimeError<P, D>> {
        self.raw.running().map_err(map_execution_error)?;
        resize_store_reservation(&self.raw.storage, self.raw.failure, reservation, bytes)
    }
}
