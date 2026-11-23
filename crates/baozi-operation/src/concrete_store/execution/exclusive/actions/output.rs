//! Actual action, scratch, and retained-owner execution without activation slots.

use super::*;
use crate::CapacityPlan;
use crate::concrete_store::StoreWorkError;
use crate::concrete_store::output::{
    StoreExecutionPolicy, StoreOutputOrigin, StoreOutputStorageBuildError,
};
use crate::ledger::WorkView;
use crate::retained::ExecutionOrdinaryStorage;

fn record_output_failure<D>(
    failure: &Cell<Option<PreparationFailureCode>>,
    cause: &StoreRuntimeError<D>,
) {
    record(
        failure,
        match cause {
            StoreRuntimeError::Control(cause) => PreparationFailureCode::from_control(cause),
            StoreRuntimeError::Ledger(_) => PreparationFailureCode::ledger(),
            _ => PreparationFailureCode::product_graph(0x544f_5554),
        },
    );
}

fn reject_output_work<D: Clone>(
    failure: &Cell<Option<PreparationFailureCode>>,
    sticky: &mut Option<StoreRuntimeError<D>>,
    cause: StoreRuntimeError<D>,
) -> StoreWorkError<D> {
    record_output_failure(failure, &cause);
    StoreWorkError::from_runtime(sticky.get_or_insert(cause).clone())
}

// Share the preflight between callback types. The callback only receives its admitted work.
#[inline(never)]
fn admit_output_work<'work, O: OperationOwner, D: Copy + fmt::Debug>(
    ordinary: &mut ExecutionOrdinaryStorage<'_, O, D>,
    work: &'work mut WorkView<'_, D>,
    sticky: &mut Option<StoreRuntimeError<D>>,
    position: usize,
    amount: u16,
    cost: u16,
) -> Result<ObservedWork<'work>, StoreWorkError<D>> {
    ordinary.before_action(cost).map_err(|cause| {
        reject_output_work(ordinary.failure, sticky, map_execution_error(cause))
    })?;
    work.admit_observed(position, u64::from(amount))
        .map_err(|cause| {
            reject_output_work(ordinary.failure, sticky, StoreRuntimeError::Ledger(cause))
        })
}

/// The original numeric execution region. No domain output or semantic proof lives here.
pub struct StoreOutputExecution<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> {
    actions: StoreActionExecution<'op, O, PP, U, D>,
    policy: StoreExecutionPolicy,
    sticky: Option<StoreRuntimeError<D>>,
    origin: StoreOutputOrigin,
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreOutputExecution<'op, O, PP, U, D>
{
    pub fn origin(&self) -> StoreOutputOrigin {
        StoreOutputOrigin {
            identity: self.origin.identity,
        }
    }

    /// Reads the original ledger's completed work without allocating or charging another action.
    pub fn consumed_work(&self) -> Result<u64, StoreRuntimeError<D>> {
        self.actions
            .context
            .work_counters(self.policy.work_dimension)
            .map(|(_, consumed)| consumed)
    }

    /// Records a runtime failure observed by the trusted builder on this execution.
    /// Returns the original latched failure without polling or admitting another action.
    pub fn reject(&mut self, cause: StoreRuntimeError<D>) -> StoreWorkError<D> {
        reject_output_work(
            self.actions.context.parts.ordinary.failure,
            &mut self.sticky,
            cause,
        )
    }

    /// Keeps the original trusted construction cause while returning the owner's typed detail.
    /// This records the existing rejection without another work action or control checkpoint.
    pub fn reject_construction<R: Copy>(
        &mut self,
        detail: R,
    ) -> StoreOutputStorageBuildError<R, D> {
        let _ = self.reject(StoreRuntimeError::ConstructionInvariantUnverified);
        StoreOutputStorageBuildError::Rejected(detail)
    }

    fn preserve<R>(
        &mut self,
        result: Result<R, StoreRuntimeError<D>>,
    ) -> Result<R, StoreWorkError<D>> {
        result.map_err(|cause| self.reject(cause))
    }

    pub fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, StoreWorkError<D>> {
        self.run_action(1, 1, action)
    }

    /// One returned action consumes one work unit and its captured control cost.
    pub fn run_bounded<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        self.run_action(1, max_cost, action)
    }

    pub fn run_copy<R: Copy>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R + Copy,
    ) -> Result<R, StoreWorkError<D>> {
        if let Some(cause) = &self.sticky {
            return Err(StoreWorkError::from_runtime(cause.clone()));
        }
        let result =
            self.actions
                .context
                .run_copy_unit(self.actions.work_position, max_cost, action);
        self.preserve(result)
    }

    /// Copies a bounded span while retaining byte-based work and weighted control cost.
    pub fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        self.run_action(bytes, bytes, action)
    }

    fn run_action<R>(
        &mut self,
        amount: u16,
        cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        if let Some(cause) = &self.sticky {
            return Err(StoreWorkError::from_runtime(cause.clone()));
        }
        if self.actions.action_pending.is_some() {
            let cause = self
                .actions
                .reject_event(StoreRuntimeError::ObservedWorkOutstanding);
            return Err(self.reject(cause));
        }
        let parts = &mut self.actions.context.parts;
        let ordinary = &mut parts.ordinary;
        let mut work = admit_output_work(
            ordinary,
            &mut parts.work.work,
            &mut self.sticky,
            self.actions.work_position,
            amount,
            cost,
        )?;
        // The callback cannot tighten this borrowed row. Keep its unfinished marker through
        // unwind, with the lexical loan owning the admitted amount until normal return.
        self.actions.action_pending = Some(cost);
        let value = action();
        work.complete_all();
        self.actions.action_pending = None;
        ordinary.completed_action(cost).map_err(|cause| {
            reject_output_work(
                ordinary.failure,
                &mut self.sticky,
                map_execution_error(cause),
            )
        })?;
        Ok(value)
    }

    /// Charges new name bytes only when the operation has an independent semantic-byte budget.
    pub fn charge_semantic_bytes(&mut self, bytes: u64) -> Result<(), StoreWorkError<D>> {
        let Some(dimension) = self.policy.semantic_bytes_dimension else {
            return Ok(());
        };
        let result = self.actions.context.charge_observed([dimension], [bytes]);
        self.preserve(result)
    }

    pub fn checkpoint(&mut self) -> Result<(), StoreWorkError<D>> {
        let result = self.actions.checkpoint();
        self.preserve(result)
    }

    pub fn report_progress(
        &mut self,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
    ) -> Result<(), StoreWorkError<D>> {
        let result = self
            .actions
            .context
            .report_progress(phase, unit, completed, total);
        self.preserve(result)
    }

    pub fn reserve(
        &mut self,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreWorkError<D>> {
        let result = self.actions.reserve(bytes);
        self.preserve(result)
    }

    /// Admits scratch backing and records the first runtime failure returned by its builder.
    pub fn build_scratch<T>(
        &mut self,
        bytes: u64,
        build: impl FnOnce(
            &mut Self,
            &mut RetainedStoreReservation<O, D>,
        ) -> Result<T, StoreRuntimeError<D>>,
    ) -> Result<(T, RetainedStoreReservation<O, D>), StoreWorkError<D>> {
        let mut reservation = self.reserve(bytes)?;
        let result = build(self, &mut reservation);
        let value = self.preserve(result)?;
        Ok((value, reservation))
    }

    pub fn validate_live_owner(
        &mut self,
        reservation: &RetainedStoreReservation<O, D>,
    ) -> Result<(), StoreWorkError<D>> {
        let result = self.actions.context.validate_live_owner(reservation);
        self.preserve(result)
    }

    pub fn resize(
        &mut self,
        reservation: &mut RetainedStoreReservation<O, D>,
        bytes: u64,
    ) -> Result<(), StoreWorkError<D>> {
        let result = self.actions.resize(reservation, bytes);
        self.preserve(result)
    }
}

mod final_storage;
pub use final_storage::{
    SharedOutputStorage, StoreBuiltOutput, StoreOutputStorage, UniqueOutputStorage,
};

#[cfg(test)]
mod tests;

pub(in crate::concrete_store) fn execute_store_output_parts<'op, O, PP, U, D, R, E>(
    parts: ExclusiveOperationParts<'op, O, PP, U, D>,
    policy: StoreExecutionPolicy,
    origin: StoreOutputOrigin,
    body: impl for<'region> FnOnce(&mut StoreOutputExecution<'region, O, PP, U, D>) -> Result<R, E>,
) -> Result<R, E>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
    E: From<StoreRuntimeError<D>>,
{
    let mut context = bind_invocation_context(parts, None);
    let mut guard = InvocationRegionGuard::new(&context);
    context.checkpoint()?;
    let actions = StoreActionExecution {
        context,
        work_position: policy.work_dimension,
        scratch_position: policy.scratch_dimension,
        action_pending: None,
    };
    let mut execution = StoreOutputExecution {
        actions,
        policy,
        sticky: None,
        origin,
    };
    let result = body(&mut execution);
    execution.actions.context.settle_returned_callback();
    if result.is_err() {
        execution.actions.context.stop_known_error();
    }
    let successful = result.is_ok() && execution.sticky.is_none();
    let closed = execution.actions.finish(successful);
    guard.resolved = true;
    match result {
        Err(cause) => Err(cause),
        Ok(value) => {
            if let Some(cause) = execution.sticky.take() {
                drop(value);
                return Err(cause.into());
            }
            closed.map(|()| value).map_err(E::from)
        }
    }
}
