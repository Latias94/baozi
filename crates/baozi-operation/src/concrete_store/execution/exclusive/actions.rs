//! Geometry action events over the invocation's unique numeric loan.

use super::*;
mod output;
use crate::retained::UNFINISHED_ACTION_CODE;
pub(in crate::concrete_store) use output::execute_store_output_parts;
pub use output::{
    SharedOutputStorage, StoreBuiltOutput, StoreOutputExecution, StoreOutputStorage,
    UniqueOutputStorage,
};

/// A borrowed action host for kernels that report separate begin and completion events.
///
/// The host owns the unfinished event and the actual unique work view. Clients receive only
/// a mutable borrow; forgetting that reference cannot discard the host's completion check.
///
pub struct StoreActionExecution<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> {
    context: StoreInvocation<'op, O, PP, U, D>,
    work_position: usize,
    scratch_position: usize,
    action_pending: Option<u16>,
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreActionExecution<'_, O, PP, U, D>
{
    /// Polls the invocation's existing cancellation and deadline owner.
    pub fn checkpoint(&mut self) -> Result<(), StoreRuntimeError<D>> {
        self.context
            .parts
            .ordinary
            .checkpoint()
            .map_err(map_execution_error)
    }

    /// Admits exactly one real action, capturing its control cost before physical execution.
    pub fn begin_action(&mut self, max_cost: u16) -> Result<(), StoreRuntimeError<D>> {
        if self.action_pending.is_some() {
            return Err(self.reject_event(StoreRuntimeError::ObservedWorkOutstanding));
        }
        self.context
            .parts
            .ordinary
            .before_action(max_cost)
            .map_err(map_execution_error)?;
        let _admission = runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .work
                .work
                .admit_observed(self.work_position, 1),
        )?;
        // This region retains the unique work view and its local event after the row loan ends.
        self.action_pending = Some(max_cost);
        Ok(())
    }

    /// Records the literal completed prefix before advancing the captured control debt.
    pub fn complete_action(&mut self) -> Result<(), StoreRuntimeError<D>> {
        let Some(cost) = self.action_pending else {
            return Err(self.reject_event(StoreRuntimeError::ObservedWorkIncomplete));
        };
        let completed = runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .work
                .work
                .complete_admitted_one(self.work_position),
        );
        self.action_pending = None;
        completed?;
        self.context
            .parts
            .ordinary
            .completed_action(cost)
            .map_err(map_execution_error)
    }

    /// Tightens the actual joint work/storage policy, retaining already completed evidence.
    pub fn tighten_dimension_policy(
        &mut self,
        dimension: usize,
        policy: DimensionPolicy,
    ) -> Result<(), StoreRuntimeError<D>> {
        self.validate_dimension(dimension)?;
        self.context
            .parts
            .ordinary
            .running()
            .map_err(map_execution_error)?;
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context.parts.work.tighten_policy(
                &mut self.context.parts.ordinary.storage,
                dimension,
                policy,
                u64::from(self.action_pending.is_some() && dimension == self.work_position),
            ),
        )
    }

    /// Copies current work facts without an alias to the numeric state.
    pub fn work_counters(&self, dimension: usize) -> Result<(u64, u64), StoreRuntimeError<D>> {
        self.validate_dimension(dimension)?;
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context.parts.work.counters(dimension),
        )
    }

    /// Reserves temporary backing on this invocation's policy scratch row.
    pub fn reserve(
        &mut self,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreRuntimeError<D>> {
        self.checkpoint()?;
        self.context.reserve_backing(self.scratch_position, bytes)
    }

    /// Reserves actual retained scratch on this original invocation.
    pub fn reserve_retained(
        &mut self,

        dimension: usize,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreRuntimeError<D>> {
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .ordinary
                .storage
                .validate_position(dimension),
        )?;
        self.checkpoint()?;
        let mut reservation = self.context.reserve_backing(dimension, bytes)?;
        if let Err(cause) = runtime_ledger(
            self.context.parts.ordinary.failure,
            reservation.raw.retain_for_output(),
        ) {
            reservation.release_storage(());
            return Err(cause);
        }
        Ok(reservation)
    }

    /// Reconciles real capacity without another poll or numeric-state borrow.
    pub fn resize(
        &self,
        reservation: &mut RetainedStoreReservation<O, D>,
        bytes: u64,
    ) -> Result<(), StoreRuntimeError<D>> {
        super::super::resize_store_reservation(
            &self.context.parts.ordinary.storage,
            self.context.parts.ordinary.failure,
            reservation,
            bytes,
        )
    }

    fn validate_dimension(&self, dimension: usize) -> Result<(), StoreRuntimeError<D>> {
        runtime_ledger(
            self.context.parts.ordinary.failure,
            self.context
                .parts
                .ordinary
                .storage
                .validate_position(dimension),
        )
    }

    fn reject_event(&self, cause: StoreRuntimeError<D>) -> StoreRuntimeError<D> {
        record(
            self.context.parts.ordinary.failure,
            PreparationFailureCode::product_graph(UNFINISHED_ACTION_CODE),
        );
        cause
    }

    fn finish(&mut self, successful: bool) -> Result<(), StoreRuntimeError<D>> {
        if self.action_pending.is_some() {
            return Err(self.reject_event(StoreRuntimeError::ObservedWorkIncomplete));
        }
        if successful {
            self.context
                .parts
                .ordinary
                .running()
                .map_err(map_execution_error)?;
            self.checkpoint()?;
        }
        Ok(())
    }
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> Drop for StoreActionExecution<'_, O, PP, U, D>
{
    fn drop(&mut self) {
        if self.action_pending.is_some() {
            record(
                self.context.parts.ordinary.failure,
                PreparationFailureCode::product_graph(UNFINISHED_ACTION_CODE),
            );
        }
    }
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> DirectStoreOperation<O, PP, U, D>
{
    /// Lends the existing action host with this operation's admitted work role.
    pub fn with_action_execution<R, E: From<StoreRuntimeError<D>>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreActionExecution<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let policy = self.policy;
        let parts = self.exclusive_parts().map_err(map_execution_error)?;
        execute_store_action_parts(parts, policy, body)
    }
}

pub(in crate::concrete_store) fn execute_store_action_parts<'op, O, PP, U, D, R, E>(
    parts: ExclusiveOperationParts<'op, O, PP, U, D>,
    policy: StoreExecutionPolicy,
    body: impl for<'region> FnOnce(&mut StoreActionExecution<'region, O, PP, U, D>) -> Result<R, E>,
) -> Result<R, E>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
    E: From<StoreRuntimeError<D>>,
{
    execute_action_region(bind_invocation_context(parts, None), policy, body)
}

fn execute_action_region<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
    R,
    E,
>(
    mut context: StoreInvocation<'op, O, PP, U, D>,
    policy: StoreExecutionPolicy,
    body: impl FnOnce(&mut StoreActionExecution<'op, O, PP, U, D>) -> Result<R, E>,
) -> Result<R, E>
where
    E: From<StoreRuntimeError<D>>,
{
    let mut guard = InvocationRegionGuard::new(&context);
    runtime_ledger(
        context.parts.ordinary.failure,
        context
            .parts
            .work
            .work
            .validate_positions([policy.work_dimension]),
    )?;
    context
        .parts
        .ordinary
        .checkpoint()
        .map_err(map_execution_error)?;
    let mut execution = StoreActionExecution {
        context,
        work_position: policy.work_dimension,
        scratch_position: policy.scratch_dimension,
        action_pending: None,
    };
    let result = body(&mut execution);
    execution.context.settle_returned_callback();
    if result.is_err() {
        execution.context.stop_known_error();
    }
    let closed = execution.finish(result.is_ok());
    match result {
        Ok(value) => match closed {
            Ok(()) => {
                guard.resolved = true;
                Ok(value)
            }
            Err(cause) => {
                drop(value);
                guard.resolved = true;
                Err(cause.into())
            }
        },
        Err(cause) => {
            guard.resolved = true;
            Err(cause)
        }
    }
}

#[cfg(test)]
mod tests;
