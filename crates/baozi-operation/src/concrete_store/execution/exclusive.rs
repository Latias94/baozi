//! Exclusive numeric execution and host-owned service/action regions over one invocation.

use super::*;
use crate::ledger::ObservedWork;
use crate::retained::{
    ExclusiveOperationParts, PreparationFailureCode, StoreExecutionState,
    record_terminal_cause_with_precedence,
};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

mod actions;
pub(in crate::concrete_store) use actions::execute_store_output_parts;
pub use actions::{
    SharedOutputStorage, StoreActionExecution, StoreBuiltOutput, StoreOutputExecution,
    StoreOutputStorage, StoreOutputStorageBuildControl,
};
mod copy_units;
mod services;
pub use services::StoreInvocationServices;

const ABANDONED: u32 = StoreExecutionState::ABANDONED;

/// Whether the host is inside the real registry invocation.
/// This contains no numeric admission or mutable work capability.
#[derive(Default)]
pub struct StoreImporterBoundary {
    active: Cell<bool>,
}

impl StoreImporterBoundary {
    /// Called by the registry host only after acquiring the actual registration permit.
    pub fn begin(&self) -> bool {
        !self.active.replace(true)
    }

    pub fn finish(&self) {
        self.active.set(false);
    }

    fn active(&self) -> bool {
        self.active.get()
    }
}

/// A physical extension call returned, or unwound while the host still owned its admission.
pub enum StoreExtensionResult<T> {
    Returned(T),
    Panicked,
}

fn mark_unwind(
    state: &Cell<StoreExecutionState>,
    failure: &Cell<Option<PreparationFailureCode>>,
    boundary: Option<&StoreImporterBoundary>,
) {
    StoreExecutionState::stop(state, StoreExecutionState::UnwindPending);
    if !boundary.is_some_and(StoreImporterBoundary::active) {
        record(failure, PreparationFailureCode::product_graph(ABANDONED));
    }
}

/// Trusted error construction can reserve/reconcile storage, but cannot admit body work.
pub struct StoreFailureStorage<'borrow, 'op, O, PP, U, D> {
    context: &'borrow mut StoreInvocation<'op, O, PP, U, D>,
}
impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreFailureStorage<'_, '_, O, PP, U, D>
{
    pub fn reserve(
        &mut self,

        dimension: usize,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreInvocationError<D>> {
        self.context.reserve_failure_storage(dimension, bytes)
    }
    pub fn resize(
        &self,
        reservation: &mut RetainedStoreReservation<O, D>,
        bytes: u64,
    ) -> Result<(), StoreInvocationError<D>> {
        self.context.resize_failure_storage(reservation, bytes)
    }
}

/// Host-owned context lending the original work, storage and control fields.
pub struct StoreInvocation<'op, O, PP, U, D> {
    parts: ExclusiveOperationParts<'op, O, PP, U, D>,
    boundary: Option<&'op StoreImporterBoundary>,
    brand: PhantomData<fn(&'op ()) -> &'op ()>,
    local: PhantomData<Rc<()>>,
}

fn record(slot: &Cell<Option<PreparationFailureCode>>, cause: PreparationFailureCode) {
    record_terminal_cause_with_precedence(slot, cause);
}

fn runtime_ledger<T, D>(
    slot: &Cell<Option<PreparationFailureCode>>,
    result: Result<T, LedgerCause<D>>,
) -> Result<T, StoreRuntimeError<D>> {
    result.map_err(|cause| {
        record(slot, PreparationFailureCode::ledger());
        StoreRuntimeError::Ledger(cause)
    })
}

/// The callback's host retains its actual row loan and unwind responsibility.
struct ActionHost<'a> {
    work: ObservedWork<'a>,
    failure: &'a Cell<Option<PreparationFailureCode>>,
    execution_state: &'a Cell<StoreExecutionState>,
    boundary: Option<&'a StoreImporterBoundary>,
    armed: bool,
}

impl ActionHost<'_> {
    fn finish(mut self, completed: bool) {
        if completed {
            self.work.complete_all();
        }
        self.armed = false;
    }
}

impl Drop for ActionHost<'_> {
    fn drop(&mut self) {
        if self.armed {
            mark_unwind(self.execution_state, self.failure, self.boundary);
        }
    }
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreInvocation<'op, O, PP, U, D>
{
    pub(in crate::concrete_store) fn before_metered_action(
        &mut self,
        cost: u16,
    ) -> Result<(), StoreRuntimeError<D>> {
        self.parts
            .ordinary
            .before_action(cost)
            .map_err(map_execution_error)
    }

    pub(in crate::concrete_store) fn completed_metered_action(
        &mut self,
        cost: u16,
    ) -> Result<(), StoreRuntimeError<D>> {
        self.parts
            .ordinary
            .completed_action(cost)
            .map_err(map_execution_error)
    }

    pub(in crate::concrete_store) fn validate_live_owner(
        &self,
        reservation: &RetainedStoreReservation<O, D>,
    ) -> Result<(), StoreRuntimeError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts
                .ordinary
                .storage
                .validate_live_owner(&reservation.raw),
        )
    }

    fn running(&self) -> Result<(), StoreInvocationError<D>> {
        crate::retained::check_execution_state(
            self.parts.ordinary.failure,
            self.parts.ordinary.execution_state,
            || self.parts.ordinary.poll.recorded_control_cause(),
        )
        .map_err(map_execution_error)
    }

    fn reject(&self, cause: StoreRuntimeError<D>) -> StoreInvocationError<D> {
        record(
            self.parts.ordinary.failure,
            PreparationFailureCode::ledger(),
        );
        cause
    }

    /// Real cancellation/deadline checkpoint; resets only this invocation's qualified debt.
    pub fn checkpoint(&mut self) -> Result<(), StoreInvocationError<D>> {
        self.running()?;
        self.prescribed_exit_checkpoint()
    }

    /// Reports through the invocation's real progress owner after its ordinary checkpoint.
    pub fn report_progress(
        &mut self,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
    ) -> Result<(), StoreInvocationError<D>> {
        self.checkpoint()?;
        self.parts
            .progress
            .report_progress(
                &mut self.parts.ordinary.poll,
                &mut self.parts.ordinary.storage,
                phase,
                unit,
                completed,
                total,
            )
            .map_err(|cause| {
                record(
                    self.parts.ordinary.failure,
                    PreparationFailureCode::from_control(&cause),
                );
                StoreRuntimeError::Control(cause)
            })
    }

    /// Trusted host-only exit poll. It never reopens body execution or clears a cause.
    pub fn prescribed_exit_checkpoint(&mut self) -> Result<(), StoreInvocationError<D>> {
        crate::retained::poll_execution(
            &mut self.parts.ordinary.poll,
            self.parts.ordinary.failure,
            self.parts.ordinary.debt,
        )
        .map_err(map_execution_error)
    }

    /// Borrows ordinary storage and poll fields, excluding work and progress.
    pub fn ordinary_storage(&mut self) -> StoreOrdinaryStorage<'_, 'op, O, PP, U, D> {
        StoreOrdinaryStorage {
            raw: &mut self.parts.ordinary,
        }
    }

    /// The root already polls; successful returned callbacks complete this admitted row.
    /// A returned outer error or unwind preserves attempts without inventing completion.
    pub fn run_observed_fallible_action<T, E>(
        &mut self,
        position: usize,
        amount: u64,
        action: impl FnOnce() -> Result<T, E>,
    ) -> Result<Result<T, E>, StoreInvocationError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.work.validate_positions([position]),
        )?;
        self.running()?;
        let host = self.admit_action(position, amount)?;
        let value = action();
        host.finish(value.is_ok());
        Ok(value)
    }

    fn admit_action(
        &mut self,
        position: usize,
        amount: u64,
    ) -> Result<ActionHost<'_>, StoreRuntimeError<D>> {
        let work = runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.work.admit_observed(position, amount),
        )?;
        Ok(ActionHost {
            work,
            failure: self.parts.ordinary.failure,
            execution_state: self.parts.ordinary.execution_state,
            boundary: self.boundary,
            armed: true,
        })
    }

    /// Installs a real joint work/storage policy between closed actions, with the old error order.
    pub fn tighten_dimension_policy(
        &mut self,
        dimension: usize,
        policy: DimensionPolicy,
    ) -> Result<(), StoreInvocationError<D>> {
        self.running()?;
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts
                .work
                .tighten_policy(&mut self.parts.ordinary.storage, dimension, policy, 0),
        )
    }

    /// Reads the original attempted and completed work without allocating.
    pub fn work_counters(&self, dimension: usize) -> Result<(u64, u64), StoreInvocationError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.counters(dimension),
        )
    }

    pub(in crate::concrete_store) fn tighten_work_limit(
        &mut self,
        dimension: usize,
        maximum: u64,
    ) -> Result<(), StoreInvocationError<D>> {
        self.running()?;
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.tighten_work_limit(
                &mut self.parts.ordinary.storage,
                dimension,
                maximum,
            ),
        )
    }

    /// Actual Vec allocation with admission on the original invocation.
    /// The returned owner remains live scratch; this method never classifies it as output.
    pub fn allocate_bytes(
        &mut self,

        dimension: usize,
        count: usize,
    ) -> Result<crate::retained::RetainedStorage<Vec<u8>>, StoreInvocationError<D>> {
        self.running()?;
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.ordinary.storage.validate_position(dimension),
        )?;
        let plan = CapacityPlan::for_type::<u8>(0, 0, count)
            .map_err(|cause| self.reject(StoreRuntimeError::Plan(cause.into())))?;
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|_| self.reject(StoreRuntimeError::AccountingOverflow))?;
        self.checkpoint()?;
        let mut reservation = self.reserve_backing(dimension, bytes)?;
        let failure = self.parts.ordinary.failure;
        let mut values = Vec::new();
        if values
            .try_reserve_exact(plan.allocator_additional())
            .is_err()
        {
            record(failure, PreparationFailureCode::domain(0x414c_4c4f));
            reservation.release_storage(values);
            return Err(StoreRuntimeError::AllocationFailed);
        }
        let actual_bytes = match plan.finish(values.len(), values.capacity()) {
            Ok(bytes) => bytes,
            Err(cause) => {
                record(failure, PreparationFailureCode::domain(0x414c_4c4f));
                reservation.release_storage(values);
                return Err(StoreRuntimeError::Plan(cause.into()));
            }
        };
        let resize = resize_store_reservation(
            &self.parts.ordinary.storage,
            failure,
            &mut reservation,
            actual_bytes,
        );
        if let Err(cause) = resize {
            record(failure, PreparationFailureCode::ledger());
            reservation.release_storage(values);
            return Err(cause);
        }
        // Allocation is an explicit control frontier on both sides. The actual payload is
        // still uniquely coupled to these admissions, so rejection has verified cleanup.
        if let Err(cause) = self.checkpoint() {
            reservation.release_storage(values);
            return Err(cause);
        }
        Ok(reservation.bind_storage(values))
    }

    fn reserve_backing(
        &mut self,

        dimension: usize,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreRuntimeError<D>> {
        let failure = self.parts.ordinary.failure;
        let raw = runtime_ledger(
            failure,
            self.parts.ordinary.storage.reserve(dimension, bytes),
        )?;
        Ok(RetainedStoreReservation::admitted(raw, bytes))
    }

    /// Trusted error construction retains its original storage and control authority.
    /// This is the existing retained reserve sequence, not allocate_bytes' extra allocation polls.
    pub fn reserve_failure_storage(
        &mut self,

        dimension: usize,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreInvocationError<D>> {
        crate::retained::check_failure_storage_state(
            self.parts.ordinary.failure,
            self.parts.ordinary.execution_state,
            || self.parts.ordinary.poll.recorded_control_cause(),
        )
        .map_err(map_execution_error)?;
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.ordinary.storage.validate_position(dimension),
        )?;
        self.parts.ordinary.poll.poll().map_err(|cause| {
            record(
                self.parts.ordinary.failure,
                PreparationFailureCode::from_control(&cause),
            );
            StoreRuntimeError::Control(cause)
        })?;
        self.parts.ordinary.debt.set(0);
        self.retain_backing(dimension, bytes)
    }

    fn retain_backing(
        &mut self,

        dimension: usize,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreInvocationError<D>> {
        let mut reservation = self.reserve_backing(dimension, bytes)?;
        if let Err(cause) = runtime_ledger(
            self.parts.ordinary.failure,
            reservation.raw.retain_for_output(),
        ) {
            reservation.release_storage(());
            return Err(cause);
        }
        Ok(reservation)
    }

    /// Reconciles the actual retained envelope using the original live reservation and admitted envelope.
    pub fn resize_failure_storage(
        &self,
        reservation: &mut RetainedStoreReservation<O, D>,
        bytes: u64,
    ) -> Result<(), StoreInvocationError<D>> {
        resize_store_reservation(
            &self.parts.ordinary.storage,
            self.parts.ordinary.failure,
            reservation,
            bytes,
        )
    }

    pub fn failure_storage(&mut self) -> StoreFailureStorage<'_, 'op, O, PP, U, D> {
        StoreFailureStorage { context: self }
    }

    /// A normal closed callback proves that any retained numeric unwind was caught locally.
    pub fn settle_returned_callback(&self) {
        StoreExecutionState::settle_caught_unwind(
            self.parts.ordinary.execution_state,
            self.parts.ordinary.failure,
        );
    }

    pub fn stop_known_error(&self) {
        StoreExecutionState::stop(
            self.parts.ordinary.execution_state,
            StoreExecutionState::KnownError,
        );
    }
}

struct RegionHost<'op, O, PP, U, D> {
    context: StoreInvocation<'op, O, PP, U, D>,
    guard: InvocationRegionGuard<'op>,
}

struct InvocationRegionGuard<'op> {
    state: &'op Cell<StoreExecutionState>,
    failure: &'op Cell<Option<PreparationFailureCode>>,
    boundary: Option<&'op StoreImporterBoundary>,
    resolved: bool,
}

enum RegionPolicy {
    RootLoan,
    Service,
    Exclusive,
}

impl<'op> InvocationRegionGuard<'op> {
    fn new<O, PP, U, D>(context: &StoreInvocation<'op, O, PP, U, D>) -> Self {
        Self {
            state: context.parts.ordinary.execution_state,
            failure: context.parts.ordinary.failure,
            boundary: context.boundary,
            resolved: false,
        }
    }
}

impl Drop for InvocationRegionGuard<'_> {
    fn drop(&mut self) {
        if !self.resolved && std::thread::panicking() {
            mark_unwind(self.state, self.failure, self.boundary);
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
    /// Admits bounded session storage before the first control or extension callback.
    pub fn reserve_initial_storage(
        &mut self,

        dimension: usize,
        bytes: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreRuntimeError<D>> {
        let parts = self.exclusive_parts().map_err(map_execution_error)?;
        let mut context = bind_invocation_context(parts, None);
        runtime_ledger(
            context.parts.ordinary.failure,
            context.parts.ordinary.storage.validate_position(dimension),
        )?;
        context.retain_backing(dimension, bytes)
    }

    /// Lends the existing numeric execution without constructing a publication baseline.
    pub fn with_exclusive_execution<R, E: From<StoreInvocationError<D>>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self.exclusive_parts().map_err(map_execution_error)?;
        execute_store_parts(parts, body)
    }

    pub fn with_root_execution<R, E: From<StoreInvocationError<D>>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self.exclusive_parts().map_err(map_execution_error)?;
        let context = bind_invocation_context(parts, Some(boundary));
        execute_invocation_region(context, RegionPolicy::RootLoan, body)
    }

    pub fn with_service_execution<R, E: From<StoreInvocationError<D>>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self.service_parts().map_err(map_execution_error)?;
        let context = bind_invocation_context(parts, Some(boundary));
        execute_invocation_region(context, RegionPolicy::Service, body)
    }

    /// Captures bounded error evidence after a returned rejection without reopening body work.
    pub fn with_failure_storage<R>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'borrow, 'op> FnOnce(StoreFailureStorage<'borrow, 'op, O, PP, U, D>) -> R,
    ) -> Result<R, StoreInvocationError<D>> {
        let parts = self.failure_storage_parts().map_err(map_execution_error)?;
        let mut context = bind_invocation_context(parts, Some(boundary));
        let mut guard = InvocationRegionGuard::new(&context);
        let result = body(context.failure_storage());
        guard.resolved = true;
        Ok(result)
    }
}

fn bind_invocation_context<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
>(
    parts: ExclusiveOperationParts<'op, O, PP, U, D>,
    boundary: Option<&'op StoreImporterBoundary>,
) -> StoreInvocation<'op, O, PP, U, D> {
    StoreInvocation {
        parts,
        boundary,
        brand: PhantomData,
        local: PhantomData,
    }
}

pub(in crate::concrete_store) fn execute_store_parts<'op, O, PP, U, D, R, E>(
    parts: ExclusiveOperationParts<'op, O, PP, U, D>,
    body: impl for<'region> FnOnce(&mut StoreInvocation<'region, O, PP, U, D>) -> Result<R, E>,
) -> Result<R, E>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
    E: From<StoreInvocationError<D>>,
{
    let context = bind_invocation_context(parts, None);
    execute_invocation_region(context, RegionPolicy::Exclusive, body)
}

fn execute_invocation_region<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
    R,
    E: From<StoreInvocationError<D>>,
>(
    context: StoreInvocation<'op, O, PP, U, D>,
    policy: RegionPolicy,
    body: impl FnOnce(&mut StoreInvocation<'op, O, PP, U, D>) -> Result<R, E>,
) -> Result<R, E> {
    let mut host = RegionHost {
        guard: InvocationRegionGuard::new(&context),
        context,
    };
    if matches!(policy, RegionPolicy::Service) {
        let result = body(&mut host.context);
        if result.is_err() {
            host.context.stop_known_error();
        }
        let result = match result {
            Err(cause) => Err(cause),
            Ok(value) => crate::retained::check_service_state(
                host.context.parts.ordinary.failure,
                host.context.parts.ordinary.execution_state,
                || host.context.parts.ordinary.poll.recorded_control_cause(),
            )
            .map_err(|cause| map_execution_error(cause).into())
            .map(|()| value),
        };
        host.guard.resolved = true;
        return result;
    }
    host.context.checkpoint()?;
    let result = body(&mut host.context);
    StoreExecutionState::settle_caught_unwind(
        host.context.parts.ordinary.execution_state,
        host.context.parts.ordinary.failure,
    );
    if result.is_err() {
        host.context.stop_known_error();
    }
    let mut close = if result.is_ok() && !matches!(policy, RegionPolicy::RootLoan) {
        host.context.running()
    } else {
        Ok(())
    };
    if result.is_ok() && close.is_ok() && matches!(policy, RegionPolicy::Exclusive) {
        close = host.context.checkpoint();
    }
    match result {
        Err(cause) => {
            host.guard.resolved = true;
            let _ = close;
            Err(cause)
        }
        Ok(value) => match close {
            Ok(()) => {
                host.guard.resolved = true;
                Ok(value)
            }
            Err(cause) => {
                drop(value);
                host.guard.resolved = true;
                Err(cause.into())
            }
        },
    }
}

#[cfg(test)]
mod tests;
