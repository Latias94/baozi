//! Actual action, scratch, and retained-owner execution without activation slots.

use super::*;
use crate::CapacityPlan;
use crate::concrete_store::StoreWorkError;
use crate::concrete_store::output::{
    StoreExecutionPolicy, StoreOutputOrigin, StoreOutputStorageBuildError,
};
use crate::ledger::{ObservedWork, RetainedStorageAttribution};
use crate::retained::{
    ExecutionOrdinaryStorage, RetainedAllocationError, RetainedStorage, SharedRetainedStorage,
};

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
    D: Copy + fmt::Debug + Send + Sync + 'static,
> {
    actions: StoreActionExecution<'op, O, PP, U, D>,
    policy: StoreExecutionPolicy,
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
    D: Copy + fmt::Debug + Send + Sync + 'static,
> {
    row: Option<ObservedWork<'borrow>>,
    ordinary: &'borrow mut ExecutionOrdinaryStorage<'op, O, PP, U, D>,
    sticky: &'borrow mut Option<StoreRuntimeError<D>>,
    strings_remaining: u64,
    action_pending: bool,
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreOutputStorageBuildControl<'_, '_, O, PP, U, D>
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
        self.run_admitted(1, max_cost, 0, action)
    }

    fn run_admitted<R>(
        &mut self,
        amount: u16,
        max_cost: u16,
        string_bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        if let Some(cause) = &self.sticky {
            return Err(StoreWorkError::from_runtime(cause.clone()));
        }
        if self.action_pending {
            return Err(self.reject(StoreRuntimeError::BuilderPanicked));
        }
        if self.strings_remaining < u64::from(string_bytes)
            || self
                .row
                .as_ref()
                .is_none_or(|row| row.remaining() < u64::from(amount))
        {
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
            .complete_units(u64::from(amount));
        self.action_pending = false;
        if let Err(cause) = self.ordinary.completed_action(max_cost) {
            return Err(self.reject(map_execution_error(cause)));
        }
        self.strings_remaining -= u64::from(string_bytes);
        Ok(value)
    }

    /// Copies one bounded string span, consuming its actual byte work and string allowance.
    pub fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        self.run_admitted(bytes, bytes, bytes, action)
    }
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

    /// Permanently narrows this invocation's original work row to an additional allowance.
    /// Existing stricter limits and all storage policies remain in force.
    pub fn tighten_remaining_work(&mut self, allowance: u64) -> Result<(), StoreRuntimeError<D>> {
        let (attempted, _) = self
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

    /// One returned action consumes one work unit and its captured control cost.
    pub fn run_bounded<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, StoreWorkError<D>> {
        self.run_action(max_cost, action)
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
        ordinary.before_action(bytes).map_err(|cause| {
            reject_output_work(
                ordinary.failure,
                &mut self.sticky,
                map_execution_error(cause),
            )
        })?;
        let mut work = parts
            .work
            .work
            .admit_observed(self.actions.work_position, u64::from(bytes))
            .map_err(|cause| {
                reject_output_work(
                    ordinary.failure,
                    &mut self.sticky,
                    StoreRuntimeError::Ledger(cause),
                )
            })?;
        // This private callback cannot reenter the event host. Keep its existing unfinished
        // marker through unwind, while the lexical row loan owns the admitted byte amount.
        self.actions.action_pending = Some(bytes);
        let value = action();
        work.complete_all();
        self.actions.action_pending = None;
        ordinary.completed_action(bytes).map_err(|cause| {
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
        self.checkpoint()?;
        let result = self
            .actions
            .context
            .reserve_backing(self.policy.scratch_dimension, bytes);
        self.preserve(result)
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

    pub fn try_share_storage<T: Send + Sync + 'static>(
        &mut self,
        source: &SharedRetainedStorage<T>,
    ) -> Result<SharedRetainedStorage<T>, StoreRuntimeError<D>> {
        self.checkpoint().map_err(StoreRuntimeError::from)?;
        Ok(source.share())
    }

    /// Binds actual storage and the backing totals qualified by the builder's capacity checks.
    pub fn try_retain_storage<T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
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

    /// Binds inline storage and its actual backing without allocating a shared owner header.
    pub fn try_retain_inline_storage<T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<RetainedStorage<T>, StoreOutputStorageBuildError<R, D>>
    where
        T: Send + Sync + 'static,
    {
        self.try_retain_inline_storage_prepared(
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
    /// The returned payload is concrete host-owned storage, with ordinary Rust destruction.
    /// Arbitrary owning plugin payloads have no retained destructor quarantine contract.
    pub fn try_retain_storage_prepared<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreRuntimeError<D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<SharedRetainedStorage<T>, StoreOutputStorageBuildError<R, D>>
    where
        T: Send + Sync + 'static,
    {
        let (value, attribution) = self.try_retain_storage_common(
            capacities,
            work,
            semantic_bytes,
            SharedRetainedStorage::<T>::header_bytes(),
            prepare,
            build,
        )?;
        SharedRetainedStorage::try_new(
            value,
            attribution.expect("shared storage owns an admitted allocation header"),
        )
        .map_err(|cause| map_allocation_error(&cause).into())
    }

    /// Uses the same admitted preparation and build protocol with an inline owner.
    /// The containing allocation covers the inline header; only actual backing is charged here.
    pub fn try_retain_inline_storage_prepared<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreRuntimeError<D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<RetainedStorage<T>, StoreOutputStorageBuildError<R, D>>
    where
        T: Send + Sync + 'static,
    {
        let (value, attribution) = self.try_retain_storage_common(
            capacities,
            work,
            semantic_bytes,
            Ok(0),
            prepare,
            build,
        )?;
        Ok(RetainedStorage::new(value, attribution))
    }

    fn try_retain_storage_common<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        header_bytes: Result<u64, RetainedAllocationError>,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreRuntimeError<D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<(T, Option<RetainedStorageAttribution>), StoreOutputStorageBuildError<R, D>> {
        self.checkpoint().map_err(StoreRuntimeError::from)?;
        if semantic_bytes > work {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified.into());
        }
        // Preserve checkpoint and work-invariant precedence over a shared-header layout error.
        let header_bytes = header_bytes.map_err(|cause| map_allocation_error(&cause))?;
        let mut bytes = header_bytes;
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
        }
        self.charge_semantic_bytes(semantic_bytes)?;
        let mut reservation = if bytes == 0 {
            None
        } else {
            Some(
                self.actions
                    .context
                    .reserve_backing(self.policy.retained_dimension, bytes)?,
            )
        };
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
            let parts = &mut self.actions.context.parts;
            let row = if work == 0 {
                None
            } else {
                Some(
                    parts
                        .work
                        .work
                        .admit_observed(self.actions.work_position, work)
                        .map_err(|cause| {
                            reject_output_work(
                                parts.ordinary.failure,
                                &mut self.sticky,
                                StoreRuntimeError::Ledger(cause),
                            )
                        })?,
                )
            };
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
        let (value, backing_bytes) = match built {
            Ok(Ok(value)) => value,
            Ok(Err(cause)) => {
                drop(reservation);
                return Err(self
                    .sticky
                    .clone()
                    .map_or(cause, StoreOutputStorageBuildError::Runtime));
            }
            Err(payload) => {
                let cause = self.reject(StoreRuntimeError::BuilderPanicked);
                // The closed builder's partial values were destroyed while unwinding the body.
                drop(reservation);
                crate::control::discard_untrusted_panic_payload(payload);
                return Err(StoreRuntimeError::from(cause).into());
            }
        };
        if let Some(cause) = self.sticky.clone() {
            drop(value);
            drop(reservation);
            return Err(cause.into());
        }
        let actual = (|| {
            let actual_bytes = header_bytes
                .checked_add(backing_bytes)
                .ok_or(StoreRuntimeError::AccountingOverflow)?;
            if actual_bytes > bytes {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified);
            }
            if let Some(reservation) = reservation.as_mut() {
                self.actions.resize(reservation, actual_bytes)?;
            }
            Ok(actual_bytes)
        })();
        let actual = match actual {
            Ok(actual) => actual,
            Err(cause) => {
                let cause = self.reject(cause);
                drop(value);
                drop(reservation);
                return Err(StoreRuntimeError::from(cause).into());
            }
        };
        if actual == 0 {
            drop(reservation);
            return Ok((value, None));
        }
        let mut reservation = reservation.expect("positive backing has prior admission");
        if let Err(cause) = reservation.raw.retain_for_output() {
            reservation.release_storage(value);
            return Err(StoreRuntimeError::Ledger(cause).into());
        }
        Ok((value, Some(reservation.raw.take_storage_owner())))
    }
}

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
    runtime_ledger(
        context.parts.ordinary.failure,
        context
            .parts
            .work
            .work
            .validate_positions([policy.work_dimension]),
    )?;
    let actions = StoreActionExecution {
        context,
        work_position: policy.work_dimension,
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
