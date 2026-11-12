//! Exclusive numeric execution and host-owned service/action regions over one invocation.

use super::*;
use crate::ledger::{WorkFrame, WorkLane, WorkView};
use crate::retained::{
    AdmittedShareWork, ExclusiveOperationParts, PreparationFailureCode, StoreExecutionState,
    checked_action_debt, record_terminal_cause_with_precedence,
};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

mod actions;
pub(in crate::concrete_store) use actions::execute_store_output_parts;
pub use actions::{StoreActionExecution, StoreOutputExecution, StoreOutputStorageBuildControl};
mod copy_units;
mod services;
pub use services::StoreInvocationServices;

const ABANDONED: u32 = StoreExecutionState::ABANDONED;
const INVALID_COST: u32 = 0x4143_4f53;

/// Disposition of the real registry invocation, independent of a movable Dormant root.
/// This contains no numeric admission or mutable work capability.
pub struct StoreImporterBoundary {
    disposition: Cell<ImporterDisposition>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImporterDisposition {
    Idle,
    Active,
    Returned,
    Panicked,
    Poisoned,
}

impl Default for StoreImporterBoundary {
    fn default() -> Self {
        Self {
            disposition: Cell::new(ImporterDisposition::Idle),
        }
    }
}

impl StoreImporterBoundary {
    /// Called by the registry host only after acquiring the actual registration permit.
    pub fn begin(&self) -> bool {
        if self.disposition.get() == ImporterDisposition::Active {
            return false;
        }
        self.disposition.set(ImporterDisposition::Active);
        true
    }
    /// A successful catch can still be poisoned by another actual invocation.
    pub fn finish_returned(&self, poisoned: bool) {
        self.disposition.set(if poisoned {
            ImporterDisposition::Poisoned
        } else {
            ImporterDisposition::Returned
        });
    }
    pub fn finish_panicked(&self) {
        self.disposition.set(ImporterDisposition::Panicked);
    }
    pub fn finish_poisoned(&self) {
        self.disposition.set(ImporterDisposition::Poisoned);
    }
    fn active(&self) -> bool {
        self.disposition.get() == ImporterDisposition::Active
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
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreInvocationError<D>> {
        self.context
            .reserve_failure_storage(dimension, bytes, allocations)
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

/// Only the host owns this guard. A forgotten client borrow cannot forget the frame.
pub(in crate::concrete_store) struct ActionHost<'a, 'op, const N: usize, D: Copy + fmt::Debug> {
    work: &'a mut WorkView<'op, D>,
    frame: WorkFrame<N>,
    admitted: [u64; N],
    failure: &'a Cell<Option<PreparationFailureCode>>,
    execution_state: &'a Cell<StoreExecutionState>,
    boundary: Option<&'a StoreImporterBoundary>,
}

impl<const N: usize, D: Copy + fmt::Debug> ActionHost<'_, '_, N, D> {
    pub(in crate::concrete_store) fn complete(
        &mut self,
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        let result = self
            .frame
            .complete_batch_with_outcome(self.work, amounts)
            .into_result();
        if result.is_err() {
            // The kernel already distinguished applied physical prefixes from unapplied failure.
            record(self.failure, PreparationFailureCode::ledger());
            let _ = self.frame.resolve(self.work, false);
        }
        result
    }

    pub(in crate::concrete_store) fn finish(mut self) -> Result<(), LedgerCause<D>> {
        let result = self.frame.resolve(self.work, false);
        if result.is_err() {
            record(self.failure, PreparationFailureCode::ledger());
        }
        result
    }

    pub(in crate::concrete_store) fn finish_partial(self) -> Result<(), LedgerCause<D>> {
        if self.frame.active {
            self.finish()
        } else {
            Ok(())
        }
    }
}

impl<const N: usize, D: Copy + fmt::Debug> Drop for ActionHost<'_, '_, N, D> {
    fn drop(&mut self) {
        if self.frame.active {
            mark_unwind(self.execution_state, self.failure, self.boundary);
            if self.frame.resolve(self.work, false).is_err() {
                record(self.failure, PreparationFailureCode::ledger());
            }
        }
    }
}

impl<D: Copy + fmt::Debug> AdmittedShareWork<D> for ActionHost<'_, '_, 2, D> {
    fn complete_reference_clone(&mut self) -> Result<(), LedgerCause<D>> {
        self.complete([self.admitted[0], 0])
    }
    fn complete_typed_handle(mut self) -> Result<(), LedgerCause<D>> {
        self.complete([0, self.admitted[1]])?;
        self.finish()
    }
    fn finish_partial(self) -> Result<(), LedgerCause<D>> {
        ActionHost::finish_partial(self)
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

    fn before(&mut self, cost: u16) -> Result<(), StoreInvocationError<D>> {
        self.running()?;
        let next = checked_action_debt(self.parts.ordinary.debt.get(), cost).map_err(|()| {
            record(
                self.parts.ordinary.failure,
                PreparationFailureCode::product_graph(INVALID_COST),
            );
            StoreRuntimeError::ExecutionStopped
        })?;
        if next.is_none() {
            self.checkpoint()?;
        }
        Ok(())
    }

    fn completed(&mut self, captured_cost: u16) -> Result<(), StoreInvocationError<D>> {
        match checked_action_debt(self.parts.ordinary.debt.get(), captured_cost) {
            Ok(Some(next)) => {
                self.parts.ordinary.debt.set(next);
                Ok(())
            }
            _ => {
                record(
                    self.parts.ordinary.failure,
                    PreparationFailureCode::product_graph(INVALID_COST),
                );
                Err(StoreRuntimeError::ExecutionStopped)
            }
        }
    }

    /// Completes a normally returned bounded invocation, including a returned semantic `Err`.
    /// The leaf receives no context. Physical-prefix completion precedes any result inspection.
    pub fn run_action<T, const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
        control_cost: u16,
        action: impl FnOnce() -> T,
    ) -> Result<T, StoreInvocationError<D>> {
        self.run_action_outcome(positions, amounts, Some(control_cost), action, |_| true)
    }

    /// A detector or validating host consumes its chunk only when the physical callback succeeds.
    /// Panics still unwind through the actual action guard to the caller's existing catch boundary.
    pub fn run_fallible_action<T, E, const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
        control_cost: u16,
        action: impl FnOnce() -> Result<T, E>,
    ) -> Result<Result<T, E>, StoreInvocationError<D>> {
        self.run_action_outcome(
            positions,
            amounts,
            Some(control_cost),
            action,
            Result::is_ok,
        )
    }

    /// A root host has already performed its prescribed poll before observed admission.
    /// This path does not add action cadence debt to that existing checkpoint policy.
    pub fn run_observed_action<T, const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
        action: impl FnOnce() -> T,
    ) -> Result<T, StoreInvocationError<D>> {
        self.run_action_outcome(positions, amounts, None, action, |_| true)
    }

    pub fn run_observed_fallible_action<T, E, const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
        action: impl FnOnce() -> Result<T, E>,
    ) -> Result<Result<T, E>, StoreInvocationError<D>> {
        self.run_action_outcome(positions, amounts, None, action, Result::is_ok)
    }

    fn run_action_outcome<T, const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
        control_cost: Option<u16>,
        action: impl FnOnce() -> T,
        consumes: impl FnOnce(&T) -> bool,
    ) -> Result<T, StoreInvocationError<D>> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.work.validate_positions(positions),
        )?;
        let captured_cost = control_cost;
        if let Some(cost) = captured_cost {
            self.before(cost)?;
        } else {
            self.running()?;
        }
        let mut host = self.admit_action(positions, amounts)?;
        let value = action();
        let completed = consumes(&value);
        if completed {
            let completion = host.complete(amounts);
            // Complete() resolves immediately on a ledger failure, before value/capture destruction.
            if let Err(cause) = completion {
                return Err(StoreRuntimeError::Ledger(cause));
            }
        }
        let finish = host.finish();
        runtime_ledger(self.parts.ordinary.failure, finish)?;
        if completed && let Some(cost) = captured_cost {
            self.completed(cost)?;
        }
        Ok(value)
    }

    pub(in crate::concrete_store) fn admit_action<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<ActionHost<'_, 'op, N, D>, StoreRuntimeError<D>> {
        let frame = runtime_ledger(
            self.parts.ordinary.failure,
            self.parts
                .work
                .work
                .admit_observed(positions, amounts, WorkLane::Producer),
        )?;
        Ok(ActionHost {
            work: &mut self.parts.work.work,
            frame,
            admitted: amounts,
            failure: self.parts.ordinary.failure,
            execution_state: self.parts.ordinary.execution_state,
            boundary: self.boundary,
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
                .tighten_policy(&mut self.parts.ordinary.storage, dimension, policy),
        )
    }

    /// Cold exact work observation, including pending competition. This does not allocate.
    pub fn work_counters(
        &self,
        dimension: usize,
    ) -> Result<(u64, u64, u64), StoreInvocationError<D>> {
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

    /// Actual Vec allocation, logical capacity reservation and physical Internal clone/handle work.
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
        let mut reservation = self.reserve_backing(dimension, bytes, u64::from(bytes != 0))?;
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
        let resize = self
            .parts
            .ordinary
            .storage
            .resize(&mut reservation.raw, actual_bytes)
            .map_err(StoreRuntimeError::Ledger)
            .and_then(|()| {
                reservation
                    .physical
                    .as_mut()
                    .expect("live allocation admission")
                    .shrink_to(actual_bytes)
                    .map_err(|cause| map_writer_error(&RetainedWriterError::Physical(cause)))
            });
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
        reservation.bind_storage(values).inspect_err(|_| {
            record(failure, PreparationFailureCode::product_graph(0x5354_4f52));
        })
    }

    fn reserve_backing(
        &mut self,

        dimension: usize,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreRuntimeError<D>> {
        let share_charges = self.parts.share_work.charges();
        let positions = share_charges.map(|(position, _)| position);
        let charges = share_charges.map(|(_, amount)| amount);
        let work = &mut self.parts.work.work;
        let failure = self.parts.ordinary.failure;
        let execution_state = self.parts.ordinary.execution_state;
        let boundary = self.boundary;
        let result = crate::retained::reserve_exclusive_backing(
            &mut self.parts.ordinary.storage,
            self.parts.account,
            dimension,
            bytes,
            allocations,
            || {
                let frame = work
                    .admit_observed(positions, charges, WorkLane::Internal)
                    .map_err(RetainedWriterError::Ledger)?;
                Ok(ActionHost {
                    work,
                    frame,
                    admitted: charges,
                    failure,
                    execution_state,
                    boundary,
                })
            },
        );
        let (raw, physical) = result.map_err(|cause| {
            let code = match &cause {
                RetainedWriterError::Ledger(_) => PreparationFailureCode::ledger(),
                _ => PreparationFailureCode::product_graph(0x5354_4f52),
            };
            record(failure, code);
            map_writer_error(&cause)
        })?;
        Ok(RetainedStoreReservation {
            raw,
            physical: Some(physical),
        })
    }

    /// Trusted error construction retains its original storage and control authority.
    /// This is the existing retained reserve sequence, not allocate_bytes' extra allocation polls.
    pub fn reserve_failure_storage(
        &mut self,

        dimension: usize,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreInvocationError<D>> {
        if self.parts.ordinary.failure.get().is_some()
            || !matches!(
                self.parts.ordinary.execution_state.get(),
                StoreExecutionState::Running | StoreExecutionState::KnownError
            )
        {
            return Err(StoreRuntimeError::ExecutionStopped);
        }
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.ordinary.storage.validate_position(dimension),
        )?;
        self.prescribed_exit_checkpoint()?;
        self.retain_backing(dimension, bytes, allocations)
    }

    fn retain_backing(
        &mut self,

        dimension: usize,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreInvocationError<D>> {
        let mut reservation = self.reserve_backing(dimension, bytes, allocations)?;
        if let Err(cause) = runtime_ledger(
            self.parts.ordinary.failure,
            reservation.raw.retain_for_output(),
        ) {
            reservation.release_storage(());
            return Err(cause);
        }
        Ok(reservation)
    }

    /// Reconciles the actual retained envelope using the same logical and physical authorities.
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
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O, D>, StoreRuntimeError<D>> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(map_execution_error)?;
        let mut context = bind_invocation_context(parts, None);
        runtime_ledger(
            context.parts.ordinary.failure,
            context.parts.ordinary.storage.validate_position(dimension),
        )?;
        context.retain_backing(dimension, bytes, allocations)
    }

    /// Lends the existing numeric execution without constructing a publication baseline.
    pub fn with_exclusive_execution<R, E: From<StoreInvocationError<D>>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(map_execution_error)?;
        execute_store_parts(parts, body)
    }

    pub fn with_root_execution<R, E: From<StoreInvocationError<D>>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(map_execution_error)?;
        let context = bind_invocation_context(parts, Some(boundary));
        execute_invocation_region(context, RegionPolicy::RootLoan, body)
    }

    pub fn with_service_execution<R, E: From<StoreInvocationError<D>>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .service_parts()
            .map_err(map_execution_error)?;
        let context = bind_invocation_context(parts, Some(boundary));
        execute_invocation_region(context, RegionPolicy::Service, body)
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
    let mut close = runtime_ledger(
        host.context.parts.ordinary.failure,
        host.context.parts.work.check_quiescent(),
    );
    if result.is_ok() && close.is_ok() && !matches!(policy, RegionPolicy::RootLoan) {
        if matches!(policy, RegionPolicy::Exclusive)
            && host.context.parts.ordinary.execution_state.get()
                == StoreExecutionState::IncompleteSuccess
        {
            record(
                host.context.parts.ordinary.failure,
                PreparationFailureCode::product_graph(ABANDONED),
            );
        }
        close = host.context.running();
        if close.is_ok() && matches!(policy, RegionPolicy::Exclusive) {
            close = host.context.checkpoint();
        }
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
