//! Actual action, scratch, and retained-owner execution without activation slots.

use super::*;
use crate::CapacityPlan;
use crate::concrete_store::StoreWorkError;
use crate::concrete_store::output::{
    StoreExecutionPolicy, StoreOutputOrigin, StoreOutputStorageBuildError,
};
use crate::ledger::ReservedProducerRow;
use crate::retained::{ExecutionOrdinaryStorage, SharedRetainedStorage, StoreOutputLineage};

fn reject_output_work<D: Clone>(
    failure: &Cell<Option<PreparationFailureCode>>,
    sticky: &mut Option<StoreRuntimeError<D>>,
    cause: StoreRuntimeError<D>,
) -> StoreWorkError<D> {
    record(
        failure,
        match &cause {
            StoreRuntimeError::Control(cause) => PreparationFailureCode::from_control(cause),
            StoreRuntimeError::Ledger(_) => PreparationFailureCode::ledger(),
            _ => PreparationFailureCode::product_graph(0x544f_5554),
        },
    );
    StoreWorkError::from_runtime(sticky.get_or_insert(cause).clone())
}

/// The original numeric execution region. No domain output or semantic proof lives here.
pub struct StoreOutputExecution<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static = StorePhaseKey,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static = StoreDimensionKey,
> {
    actions: StoreActionExecution<'op, O, PP, U, P, D>,
    policy: StoreExecutionPolicy<P, D>,
    source: Option<&'op StoreOutputLineage>,
    sticky: Option<StoreRuntimeError<D>>,
    origin: StoreOutputOrigin,
}

/// Exact admitted work for one physical typed retained allocation.
pub struct StoreOutputStorageBuildControl<
    'borrow,
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static = StorePhaseKey,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static = StoreDimensionKey,
> {
    row: Option<ReservedProducerRow<'borrow, D>>,
    ordinary: &'borrow mut ExecutionOrdinaryStorage<'op, O, P, PP, U, D>,
    sticky: &'borrow mut Option<StoreRuntimeError<D>>,
    strings_remaining: u64,
    action_pending: bool,
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> StoreOutputStorageBuildControl<'_, '_, O, PP, U, P, D>
{
    fn reject(&mut self, cause: StoreRuntimeError<D>) -> StoreWorkError<D> {
        reject_output_work(self.ordinary.failure, self.sticky, cause)
    }

    pub fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, StoreWorkError<D>> {
        self.run_bounded(1, action)
    }

    /// One bounded action consumes one admitted work unit and its real control cost.
    pub fn run_bounded<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        if let Some(cause) = &self.sticky {
            return Err(StoreWorkError::from_runtime(cause.clone()));
        }
        if self.action_pending {
            return Err(self.reject(StoreRuntimeError::BuilderPanicked));
        }
        if self.row.as_ref().is_none_or(|row| row.remaining() == 0) {
            return Err(self.reject(StoreRuntimeError::ObservedWorkExceedsAdmitted));
        }
        if let Err(cause) = self.ordinary.before_action(max_cost) {
            return Err(self.reject(map_execution_error(cause)));
        }
        // A builder may catch the action's unwind; it must not regain success eligibility.
        self.action_pending = true;
        let value = action();
        self.row
            .as_mut()
            .expect("the factory owns its admitted row throughout the action")
            .complete_unit();
        self.action_pending = false;
        if let Err(cause) = self.ordinary.completed_action(max_cost) {
            return Err(self.reject(map_execution_error(cause)));
        }
        Ok(value)
    }

    pub fn run_string_unit<R>(
        &mut self,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        if let Some(cause) = &self.sticky {
            return Err(StoreWorkError::from_runtime(cause.clone()));
        }
        if self.action_pending {
            return Err(self.reject(StoreRuntimeError::BuilderPanicked));
        }
        if self.strings_remaining == 0 {
            return Err(self.reject(StoreRuntimeError::ObservedWorkExceedsAdmitted));
        }
        let value = self.run_unit(action)?;
        self.strings_remaining -= 1;
        Ok(value)
    }
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> StoreOutputExecution<'op, O, PP, U, P, D>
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
            .map(|(_, consumed, _)| consumed)
    }

    /// Permanently narrows this invocation's original work row to an additional allowance.
    /// Existing stricter limits and all byte/commitment policies remain in force.
    pub fn tighten_remaining_work(&mut self, allowance: u64) -> Result<(), StoreRuntimeError<D>> {
        let (attempted, _, _) = self
            .actions
            .context
            .work_counters(self.policy.work_dimension)?;
        let maximum = attempted.saturating_add(allowance);
        self.actions
            .context
            .tighten_work_limit(self.policy.work_dimension, maximum)
    }

    fn reject(&mut self, cause: StoreRuntimeError<D>) -> StoreWorkError<D> {
        reject_output_work(
            self.actions.context.parts.ordinary.failure,
            &mut self.sticky,
            cause,
        )
    }

    fn preserve<R>(
        &mut self,
        result: Result<R, StoreRuntimeError<D>>,
    ) -> Result<R, StoreWorkError<D>> {
        result.map_err(|cause| self.reject(cause))
    }

    pub fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, StoreWorkError<D>> {
        self.run_action(1, action)
    }

    fn run_action<R>(
        &mut self,
        cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        if let Some(cause) = &self.sticky {
            return Err(StoreWorkError::from_runtime(cause.clone()));
        }
        let admitted = self.actions.begin_action(cost);
        self.preserve(admitted)?;
        let value = action();
        let completed = self.actions.complete_action();
        self.preserve(completed)?;
        Ok(value)
    }

    pub fn run_copy<R: Copy>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R + Copy,
    ) -> Result<R, StoreWorkError<D>> {
        if let Some(cause) = &self.sticky {
            return Err(StoreWorkError::from_runtime(cause.clone()));
        }
        let layout = StoreInvocationLayout {
            raw: self.actions.layout,
            brand: PhantomData,
            local: PhantomData,
        };
        let result =
            self.actions
                .context
                .run_copy_unit(layout, &mut self.actions.pending, max_cost, action);
        self.preserve(result)
    }

    pub fn run_string_unit<R>(
        &mut self,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        self.run_unit(action)
    }

    /// Charges new name bytes only when the operation has an independent semantic-byte budget.
    pub fn charge_semantic_bytes(&mut self, bytes: u64) -> Result<(), StoreWorkError<D>> {
        let Some(dimension) = self.policy.semantic_bytes_dimension else {
            return Ok(());
        };
        let layout = self.actions.context.bind_group([dimension]);
        let layout = self.preserve(layout)?;
        let result = self.actions.context.charge_observed_bound(layout, [bytes]);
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
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, P, D>, StoreWorkError<D>> {
        self.checkpoint()?;
        let result = if allocations == 0 {
            self.actions.context.ordinary_storage().reserve(
                self.policy.phase,
                self.policy.scratch_dimension,
                bytes,
            )
        } else {
            self.actions.context.reserve_backing(
                self.policy.phase,
                self.policy.scratch_dimension,
                bytes,
                allocations,
            )
        };
        self.preserve(result)
    }

    pub fn validate_live_owner(
        &mut self,
        reservation: &RetainedStoreReservation<O, P, D>,
    ) -> Result<(), StoreWorkError<D>> {
        let result = self.actions.context.validate_live_owner(reservation);
        self.preserve(result)
    }

    pub fn resize(
        &mut self,
        reservation: &mut RetainedStoreReservation<O, P, D>,
        bytes: u64,
    ) -> Result<(), StoreWorkError<D>> {
        let result = self.actions.resize(reservation, bytes);
        self.preserve(result)
    }

    #[allow(
        clippy::result_large_err,
        reason = "failed physical sharing retains inline evidence without another allocation"
    )]
    pub fn try_share_storage<T: Send + Sync + 'static>(
        &mut self,
        source: &SharedRetainedStorage<T>,
    ) -> Result<SharedRetainedStorage<T>, StoreRuntimeError<D>> {
        self.checkpoint().map_err(StoreRuntimeError::from)?;
        let lineage = self.source.ok_or(StoreRuntimeError::InvalidSourceSlot)?;
        let context = &mut self.actions.context;
        let account = context.parts.account;
        let charges = context.parts.share_work.charges();
        let layout = context
            .parts
            .work
            .bind(charges.map(|(dimension, _)| dimension))
            .map_err(StoreRuntimeError::Ledger)?;
        let amounts = charges.map(|(_, amount)| amount);
        let parts = &mut context.parts;
        let result = lineage
            .share_storage_with(account, source, || {
                let frame = layout
                    .admit_observed(&mut parts.work.work, amounts, WorkLane::Internal)
                    .map_err(RetainedWriterError::Ledger)?;
                Ok(ActionHost {
                    work: &mut parts.work.work,
                    layout,
                    frame,
                    admitted: amounts,
                    failure: parts.ordinary.failure,
                    execution_state: parts.ordinary.execution_state,
                    boundary: context.boundary,
                })
            })
            .map_err(|cause| map_writer_error(&cause));
        self.preserve(result).map_err(StoreRuntimeError::from)
    }

    /// Binds actual storage and the backing totals qualified by the builder's capacity checks.
    pub fn try_retain_storage<T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, P, D>,
        ) -> Result<(T, u64, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<SharedRetainedStorage<T>, StoreOutputStorageBuildError<R, D>>
    where
        T: Send + Sync + 'static,
    {
        self.try_retain_storage_prepared(
            capacities,
            work,
            semantic_bytes,
            |_| Ok(()),
            |(), control| build(control),
        )
    }

    /// After preparation, admits the planned factory envelope upfront, consumes only returned
    /// actions, and releases unused pending work on exit.
    /// Actual backing totals are reconciled before binding the shared owner header.
    pub fn try_retain_storage_prepared<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreRuntimeError<D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, P, D>,
        ) -> Result<(T, u64, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<SharedRetainedStorage<T>, StoreOutputStorageBuildError<R, D>>
    where
        T: Send + Sync + 'static,
    {
        self.checkpoint().map_err(StoreRuntimeError::from)?;
        if semantic_bytes > work {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified.into());
        }
        let header_bytes = SharedRetainedStorage::<T>::header_bytes()
            .map_err(|cause| map_writer_error(&RetainedWriterError::Physical(cause)))?;
        let mut bytes = header_bytes;
        let mut allocations = 1_u64;
        for capacity in capacities {
            if capacity.original_len() != 0 || capacity.original_capacity() != 0 {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified.into());
            }
            let allocation = capacity
                .envelope_delta_bytes()
                .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
            bytes = bytes
                .checked_add(allocation)
                .ok_or(StoreRuntimeError::AccountingOverflow)?;
            allocations = allocations
                .checked_add(u64::from(allocation != 0))
                .ok_or(StoreRuntimeError::AccountingOverflow)?;
        }
        self.charge_semantic_bytes(semantic_bytes)?;
        let mut reservation = self.actions.context.reserve_backing(
            self.policy.phase,
            self.policy.retained_dimension,
            bytes,
            allocations,
        )?;
        let mut frame = None;
        let built = catch_unwind(AssertUnwindSafe(|| {
            let prepared = prepare(self)?;
            if let Some(cause) = &self.sticky {
                return Err(StoreOutputStorageBuildError::Runtime(cause.clone()));
            }
            if self.actions.action_pending.is_some() {
                return Err(StoreRuntimeError::ObservedWorkOutstanding.into());
            }
            let running = self
                .actions
                .context
                .parts
                .ordinary
                .running()
                .map_err(map_execution_error);
            self.preserve(running)?;
            let resolved = self.actions.resolve_pending();
            self.preserve(resolved)?;
            if work != 0 {
                let admitted = self
                    .actions
                    .layout
                    .admit_observed(
                        &mut self.actions.context.parts.work.work,
                        [work],
                        WorkLane::Producer,
                    )
                    .map_err(StoreRuntimeError::Ledger);
                frame = Some(self.preserve(admitted)?);
            }
            let parts = &mut self.actions.context.parts;
            let row = frame
                .as_mut()
                .map(|frame| {
                    frame
                        .borrow_reserved_producer_row(&self.actions.layout, &mut parts.work.work)
                        .map_err(|cause| {
                            reject_output_work(
                                parts.ordinary.failure,
                                &mut self.sticky,
                                StoreRuntimeError::Ledger(cause),
                            )
                        })
                })
                .transpose()?;
            let mut control = StoreOutputStorageBuildControl {
                row,
                ordinary: &mut parts.ordinary,
                sticky: &mut self.sticky,
                strings_remaining: semantic_bytes,
                action_pending: false,
            };
            let result = build(prepared, &mut control);
            if control.action_pending {
                let cause = control.reject(StoreRuntimeError::BuilderPanicked);
                drop(result);
                return Err(StoreOutputStorageBuildError::Runtime(cause.into()));
            }
            if result.is_ok()
                && (control.row.as_ref().is_some_and(|row| row.remaining() != 0)
                    || control.strings_remaining != 0)
            {
                let cause = control.reject(StoreRuntimeError::ObservedWorkIncomplete);
                if let Ok(value) = result {
                    drop(value);
                }
                return Err(StoreOutputStorageBuildError::Runtime(cause.into()));
            }
            result
        }));
        if let Ok(Err(StoreOutputStorageBuildError::Runtime(cause))) = &built {
            let _ = self.reject(cause.clone());
        }
        if built.is_err() {
            let _ = self.reject(StoreRuntimeError::BuilderPanicked);
        }
        let resolved = self.actions.resolve_pending();
        let _ = self.preserve(resolved);
        if let Some(frame) = &mut frame {
            let resolved = frame
                .resolve(
                    &self.actions.layout,
                    &mut self.actions.context.parts.work.work,
                    false,
                )
                .map_err(StoreRuntimeError::Ledger);
            let _ = self.preserve(resolved);
        }
        let (value, backing_bytes, backing_allocations) = match built {
            Ok(Ok(value)) => value,
            Ok(Err(cause)) => {
                reservation.release_storage(());
                return Err(self
                    .sticky
                    .clone()
                    .map_or(cause, StoreOutputStorageBuildError::Runtime));
            }
            Err(payload) => {
                let cause = self.reject(StoreRuntimeError::BuilderPanicked);
                reservation.raw.retain_fail_closed_in_place();
                if let Some(physical) = &reservation.physical {
                    physical.record_unresolved();
                }
                std::mem::forget(reservation);
                crate::control::discard_untrusted_panic_payload(payload);
                return Err(StoreRuntimeError::from(cause).into());
            }
        };
        if let Some(cause) = self.sticky.clone() {
            reservation.release_storage(value);
            return Err(cause.into());
        }
        let actual = (|| {
            let actual_bytes = header_bytes
                .checked_add(backing_bytes)
                .ok_or(StoreRuntimeError::AccountingOverflow)?;
            let actual_allocations = 1_u64
                .checked_add(backing_allocations)
                .ok_or(StoreRuntimeError::AccountingOverflow)?;
            if actual_bytes > bytes
                || actual_allocations > allocations
                || (backing_bytes == 0) != (backing_allocations == 0)
                || backing_allocations > backing_bytes
            {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified);
            }
            self.actions.resize(&mut reservation, actual_bytes)?;
            reservation
                .physical
                .as_mut()
                .expect("admitted typed backing")
                .shrink_to_shape(actual_bytes, actual_allocations)
                .map_err(|cause| map_writer_error(&RetainedWriterError::Physical(cause)))
        })();
        if let Err(cause) = actual {
            let cause = self.reject(cause);
            reservation.release_storage(value);
            return Err(StoreRuntimeError::from(cause).into());
        }
        let physical = reservation.physical.take().expect("admitted typed backing");
        let storage = match physical.try_bind_shared(value) {
            Ok(storage) => storage,
            Err(cause) => {
                if cause.charge_retained() {
                    reservation.raw.retain_fail_closed_in_place();
                }
                return Err(map_writer_error(&RetainedWriterError::Physical(cause)).into());
            }
        };
        reservation
            .raw
            .retain_for_output()
            .map_err(StoreRuntimeError::Ledger)?;
        Ok(storage.with_attribution(reservation.raw.take_storage_owner()))
    }
}

#[cfg(test)]
mod tests;

pub(in crate::concrete_store) fn execute_store_output_parts<'op, O, PP, U, P, D, R, E>(
    parts: ExclusiveOperationParts<'op, O, P, PP, U, D>,
    policy: StoreExecutionPolicy<P, D>,
    source: Option<&'op StoreOutputLineage>,
    origin: StoreOutputOrigin,
    body: impl for<'region> FnOnce(&mut StoreOutputExecution<'region, O, PP, U, P, D>) -> Result<R, E>,
) -> Result<R, E>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    E: From<StoreRuntimeError<D>>,
{
    let mut context = bind_invocation_context(parts, None);
    let mut guard = InvocationRegionGuard::new(&context);
    context.checkpoint()?;
    let layout = runtime_ledger(
        context.parts.ordinary.failure,
        context.parts.work.bind([policy.work_dimension]),
    )?;
    let actions = StoreActionExecution {
        context,
        layout,
        pending: None,
        action_pending: None,
    };
    let mut execution = StoreOutputExecution {
        actions,
        policy,
        source,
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
