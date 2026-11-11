//! Exclusive numeric execution and host-owned service/action regions over one invocation.

use super::*;
use crate::ledger::{WorkFrame, WorkLane, WorkLayout, WorkView};
use crate::retained::{
    AdmittedShareWork, ExclusiveOperationParts, PreparationFailureCode, StoreExecutionState,
    checked_action_debt, record_terminal_cause_with_precedence,
};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

mod actions;
pub(in crate::concrete_store) use actions::execute_store_action_parts;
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
pub struct StoreFailureStorage<'borrow, 'op, O, PP, U> {
    context: &'borrow mut StoreInvocation<'op, O, PP, U>,
}
impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> StoreFailureStorage<'_, '_, O, PP, U> {
    pub fn reserve(
        &mut self,
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O>, StoreInvocationError> {
        self.context
            .reserve_failure_storage(phase, dimension, bytes, allocations)
    }
    pub fn resize(
        &self,
        reservation: &mut RetainedStoreReservation<O>,
        bytes: u64,
    ) -> Result<(), StoreInvocationError> {
        self.context.resize_failure_storage(reservation, bytes)
    }
}

/// Immutable layout branded by the exclusive invocation. It is neither a permit nor an owner.
#[derive(Clone, Copy)]
pub struct StoreInvocationLayout<'op, const N: usize> {
    raw: WorkLayout<N>,
    brand: PhantomData<fn(&'op ()) -> &'op ()>,
    local: PhantomData<Rc<()>>,
}

/// Host-owned context; clients receive only a mutable borrow from `with_exclusive_execution`.
///
/// A leaf cannot reenter the context while its action is admitted (paired with the valid example):
///
/// ```
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::{
///     StoreInvocation, StoreInvocationError, StoreInvocationLayout,
/// };
/// fn valid<'op, O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     context: &mut StoreInvocation<'op, O, P, U>, layout: StoreInvocationLayout<'op, 1>,
/// ) -> Result<(), StoreInvocationError> {
///     let mut output = 0;
///     context.run_action(layout, [1], 3, || output = 7)?;
///     context.checkpoint()?;
///     assert_eq!(output, 7);
///     Ok(())
/// }
/// ```
///
/// ```compile_fail,E0499
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::{
///     StoreInvocation, StoreInvocationError, StoreInvocationLayout,
/// };
/// fn reenter<'op, O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     context: &mut StoreInvocation<'op, O, P, U>, layout: StoreInvocationLayout<'op, 1>,
/// ) -> Result<(), StoreInvocationError> {
///     let action_context = &mut *context;
///     context.run_action(layout, [1], 3, || action_context.checkpoint())?;
///     Ok(())
/// }
/// ```
///
/// Layouts cannot escape the generative region, while an owned scalar result can:
///
/// ```
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey};
/// use baozi_operation::__retained_store_integration::authority::RetainedStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn owned<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     operation: &mut RetainedStoreOperation<'_, O, P, U>, key: StoreDimensionKey,
/// ) -> Result<u64, StoreInvocationError> {
///     operation.with_exclusive_execution::<_, StoreInvocationError>(|context| {
///         let layout = context.bind_group([key])?;
///         context.run_action(layout, [1], 2, || 9)
///     })
/// }
/// ```
///
/// ```compile_fail
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey};
/// use baozi_operation::__retained_store_integration::authority::RetainedStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn escape<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     operation: &mut RetainedStoreOperation<'_, O, P, U>, key: StoreDimensionKey,
/// ) {
///     let _escaped = operation.with_exclusive_execution::<_, StoreInvocationError>(|context| context.bind_group([key]));
/// }
/// ```
///
/// Two invocations cannot exchange invariant layouts, even when both operations are live:
///
/// ```compile_fail
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey};
/// use baozi_operation::__retained_store_integration::authority::RetainedStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn mix<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     first: &mut RetainedStoreOperation<'_, O, P, U>, second: &mut RetainedStoreOperation<'_, O, P, U>,
///     key: StoreDimensionKey,
/// ) {
///     first.with_exclusive_execution::<_, StoreInvocationError>(|outer| {
///         let layout = outer.bind_group([key])?;
///         second.with_exclusive_execution::<_, StoreInvocationError>(|inner| inner.run_action(layout, [1], 1, || ()))
///     }).unwrap();
/// }
/// ```
///
/// The host's mutable context cannot be returned or swapped with another host's context.
/// The owned-result and separate-invocation positive examples use these same valid APIs:
///
/// ```compile_fail
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::RetainedStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn context_escape<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     operation: &mut RetainedStoreOperation<'_, O, P, U>,
/// ) {
///     let _escaped = operation.with_exclusive_execution::<_, StoreInvocationError>(|context| Ok(context));
/// }
/// ```
///
/// ```compile_fail
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::RetainedStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn context_swap<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     first: &mut RetainedStoreOperation<'_, O, P, U>, second: &mut RetainedStoreOperation<'_, O, P, U>,
/// ) {
///     first.with_exclusive_execution::<_, StoreInvocationError>(|outer| {
///         second.with_exclusive_execution::<_, StoreInvocationError>(|inner| {
///             std::mem::swap(outer, inner);
///             Ok(())
///         })
///     }).unwrap();
/// }
/// ```
///
/// ```
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey};
/// use baozi_operation::__retained_store_integration::authority::RetainedStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn separate<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     first: &mut RetainedStoreOperation<'_, O, P, U>, second: &mut RetainedStoreOperation<'_, O, P, U>,
///     first_key: StoreDimensionKey, second_key: StoreDimensionKey,
/// ) -> Result<(u64, u64), StoreInvocationError> {
///     let left = first.with_exclusive_execution::<_, StoreInvocationError>(|context| {
///         let layout = context.bind_group([first_key])?;
///         context.run_action(layout, [1], 2, || 7)
///     })?;
///     let right = second.with_exclusive_execution::<_, StoreInvocationError>(|context| {
///         let layout = context.bind_group([second_key])?;
///         context.run_action(layout, [1], 3, || 9)
///     })?;
///     Ok((left, right))
/// }
/// ```
///
/// Scoped threads exercise the local authority requirement without relying on `'static`:
///
/// ```
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey};
/// use baozi_operation::__retained_store_integration::authority::RetainedStoreOperation;
/// use baozi_operation::__retained_store_integration::authority::StoreInvocationError;
/// fn send_owned<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     operation: &mut RetainedStoreOperation<'_, O, P, U>, key: StoreDimensionKey,
/// ) -> Result<u64, StoreInvocationError> {
///     let owned_fact = operation.with_exclusive_execution::<_, StoreInvocationError>(|context| {
///         let layout = context.bind_group([key])?;
///         context.run_action(layout, [1], 2, || 9_u64)
///     })?;
///     Ok(std::thread::scope(|threads| threads.spawn(move || owned_fact).join().unwrap()))
/// }
/// ```
///
/// ```compile_fail,E0277
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// use baozi_operation::__retained_store_integration::authority::StoreInvocation;
/// fn send<O: OperationOwner, P: ProgressPhase, U: ProgressUnit>(
///     context: &mut StoreInvocation<'_, O, P, U>,
/// ) {
///     std::thread::scope(|threads| { threads.spawn(move || context.checkpoint()); });
/// }
/// ```
pub struct StoreInvocation<'op, O, PP, U> {
    parts: ExclusiveOperationParts<'op, O, StorePhaseKey, PP, U, StoreDimensionKey>,
    domain: &'op StoreKeyDomain,
    share_layout: Option<WorkLayout<2>>,
    boundary: Option<&'op StoreImporterBoundary>,
    brand: PhantomData<fn(&'op ()) -> &'op ()>,
    local: PhantomData<Rc<()>>,
}

fn record(slot: &Cell<Option<PreparationFailureCode>>, cause: PreparationFailureCode) {
    record_terminal_cause_with_precedence(slot, cause);
}

fn runtime_ledger<T>(
    slot: &Cell<Option<PreparationFailureCode>>,
    result: Result<T, LedgerCause<StoreDimensionKey>>,
) -> Result<T, StoreRuntimeError> {
    result.map_err(|cause| {
        record(slot, PreparationFailureCode::ledger());
        StoreRuntimeError::Ledger(cause)
    })
}

/// Only the host owns this guard. A forgotten client borrow cannot forget the frame.
pub(in crate::concrete_store) struct ActionHost<'a, 'op, const N: usize> {
    work: &'a mut WorkView<'op, StoreDimensionKey>,
    layout: WorkLayout<N>,
    frame: WorkFrame<N>,
    admitted: [u64; N],
    failure: &'a Cell<Option<PreparationFailureCode>>,
    execution_state: &'a Cell<StoreExecutionState>,
    boundary: Option<&'a StoreImporterBoundary>,
}

impl<const N: usize> ActionHost<'_, '_, N> {
    pub(in crate::concrete_store) fn complete(
        &mut self,
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<StoreDimensionKey>> {
        let result = self
            .frame
            .complete_batch_with_outcome(&self.layout, self.work, amounts)
            .into_result();
        if result.is_err() {
            // The kernel already distinguished applied physical prefixes from unapplied failure.
            record(self.failure, PreparationFailureCode::ledger());
            let _ = self.frame.resolve(&self.layout, self.work, false);
        }
        result
    }

    pub(in crate::concrete_store) fn finish(
        mut self,
    ) -> Result<(), LedgerCause<StoreDimensionKey>> {
        let result = self.frame.resolve(&self.layout, self.work, false);
        if result.is_err() {
            record(self.failure, PreparationFailureCode::ledger());
        }
        result
    }

    pub(in crate::concrete_store) fn finish_partial(
        self,
    ) -> Result<(), LedgerCause<StoreDimensionKey>> {
        if self.frame.active {
            self.finish()
        } else {
            Ok(())
        }
    }
}

impl<const N: usize> Drop for ActionHost<'_, '_, N> {
    fn drop(&mut self) {
        if self.frame.active {
            mark_unwind(self.execution_state, self.failure, self.boundary);
            if self.frame.resolve(&self.layout, self.work, false).is_err() {
                record(self.failure, PreparationFailureCode::ledger());
            }
        }
    }
}

impl AdmittedShareWork<StoreDimensionKey> for ActionHost<'_, '_, 2> {
    fn complete_reference_clone(&mut self) -> Result<(), LedgerCause<StoreDimensionKey>> {
        self.complete([self.admitted[0], 0])
    }
    fn complete_typed_handle(mut self) -> Result<(), LedgerCause<StoreDimensionKey>> {
        self.complete([0, self.admitted[1]])?;
        self.finish()
    }
    fn finish_partial(self) -> Result<(), LedgerCause<StoreDimensionKey>> {
        ActionHost::finish_partial(self)
    }
}

impl<'op, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> StoreInvocation<'op, O, PP, U> {
    pub(in crate::concrete_store) fn before_metered_action(
        &mut self,
        cost: u16,
    ) -> Result<(), StoreRuntimeError> {
        self.parts
            .ordinary
            .before_action(cost)
            .map_err(map_execution_error)
    }

    pub(in crate::concrete_store) fn completed_metered_action(
        &mut self,
        cost: u16,
    ) -> Result<(), StoreRuntimeError> {
        self.parts
            .ordinary
            .completed_action(cost)
            .map_err(map_execution_error)
    }

    pub(in crate::concrete_store) fn validate_live_owner(
        &self,
        reservation: &RetainedStoreReservation<O>,
    ) -> Result<(), StoreRuntimeError> {
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts
                .ordinary
                .storage
                .validate_live_owner(&reservation.raw),
        )
    }

    fn running(&self) -> Result<(), StoreInvocationError> {
        crate::retained::check_execution_state(
            self.parts.ordinary.failure,
            self.parts.ordinary.execution_state,
            || self.parts.ordinary.poll.recorded_control_cause(),
        )
        .map_err(map_execution_error)
    }

    fn reject(&self, cause: StoreRuntimeError) -> StoreInvocationError {
        record(
            self.parts.ordinary.failure,
            PreparationFailureCode::ledger(),
        );
        cause
    }

    /// Binds membership, duplicate representatives and catalog completion order exactly once.
    pub fn bind_group<const N: usize>(
        &mut self,
        dimensions: [StoreDimensionKey; N],
    ) -> Result<StoreInvocationLayout<'op, N>, StoreInvocationError> {
        self.bind_work(dimensions)
    }

    pub(in crate::concrete_store) fn bind_work<const N: usize>(
        &mut self,
        dimensions: [StoreDimensionKey; N],
    ) -> Result<StoreInvocationLayout<'op, N>, StoreRuntimeError> {
        self.parts.ordinary.running().map_err(map_execution_error)?;
        for dimension in dimensions {
            if !self.domain.owns_dimension(dimension) {
                record(
                    self.parts.ordinary.failure,
                    PreparationFailureCode::ledger(),
                );
                return Err(StoreRuntimeError::ForeignDimensionDomain { dimension });
            }
        }
        let raw = runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.bind(dimensions),
        )?;
        Ok(StoreInvocationLayout {
            raw,
            brand: PhantomData,
            local: PhantomData,
        })
    }

    /// Real cancellation/deadline checkpoint; resets only this invocation's qualified debt.
    pub fn checkpoint(&mut self) -> Result<(), StoreInvocationError> {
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
    ) -> Result<(), StoreInvocationError> {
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
    pub fn prescribed_exit_checkpoint(&mut self) -> Result<(), StoreInvocationError> {
        crate::retained::poll_execution(
            &mut self.parts.ordinary.poll,
            self.parts.ordinary.failure,
            self.parts.ordinary.debt,
        )
        .map_err(map_execution_error)
    }

    /// Borrows ordinary storage and poll fields, excluding work and progress.
    pub fn ordinary_storage(&mut self) -> StoreOrdinaryStorage<'_, 'op, O, PP, U> {
        StoreOrdinaryStorage {
            domain: self.domain,
            raw: &mut self.parts.ordinary,
        }
    }

    fn before(&mut self, cost: u16) -> Result<(), StoreInvocationError> {
        self.running()?;
        let next = checked_action_debt(self.parts.ordinary.debt.get(), cost).map_err(|()| {
            record(
                self.parts.ordinary.failure,
                PreparationFailureCode::product_graph(INVALID_COST),
            );
            StoreRuntimeError::FallbackOnly
        })?;
        if next.is_none() {
            self.checkpoint()?;
        }
        Ok(())
    }

    fn completed(&mut self, captured_cost: u16) -> Result<(), StoreInvocationError> {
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
                Err(StoreRuntimeError::FallbackOnly)
            }
        }
    }

    /// Completes a normally returned bounded invocation, including a returned semantic `Err`.
    /// The leaf receives no context. Physical-prefix completion precedes any result inspection.
    pub fn run_action<T, const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
        control_cost: u16,
        action: impl FnOnce() -> T,
    ) -> Result<T, StoreInvocationError> {
        self.run_action_outcome(layout, amounts, Some(control_cost), action, |_| true)
    }

    /// A detector or validating host consumes its chunk only when the physical callback succeeds.
    /// Panics still unwind through the actual action guard to the caller's existing catch boundary.
    pub fn run_fallible_action<T, P, const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
        control_cost: u16,
        action: impl FnOnce() -> Result<T, P>,
    ) -> Result<Result<T, P>, StoreInvocationError> {
        self.run_action_outcome(layout, amounts, Some(control_cost), action, Result::is_ok)
    }

    /// A root host has already performed its prescribed poll before observed admission.
    /// This path does not add action cadence debt to that existing checkpoint policy.
    pub fn run_observed_action<T, const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
        action: impl FnOnce() -> T,
    ) -> Result<T, StoreInvocationError> {
        self.run_action_outcome(layout, amounts, None, action, |_| true)
    }

    pub fn run_observed_fallible_action<T, P, const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
        action: impl FnOnce() -> Result<T, P>,
    ) -> Result<Result<T, P>, StoreInvocationError> {
        self.run_action_outcome(layout, amounts, None, action, Result::is_ok)
    }

    fn run_action_outcome<T, const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
        control_cost: Option<u16>,
        action: impl FnOnce() -> T,
        consumes: impl FnOnce(&T) -> bool,
    ) -> Result<T, StoreInvocationError> {
        let captured_cost = control_cost;
        if let Some(cost) = captured_cost {
            self.before(cost)?;
        } else {
            self.running()?;
        }
        let mut host = self.admit_action(layout, amounts)?;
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
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
    ) -> Result<ActionHost<'_, 'op, N>, StoreRuntimeError> {
        let frame = runtime_ledger(
            self.parts.ordinary.failure,
            layout
                .raw
                .admit_observed(&mut self.parts.work.work, amounts, WorkLane::Producer),
        )?;
        Ok(ActionHost {
            work: &mut self.parts.work.work,
            layout: layout.raw,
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
        dimension: StoreDimensionKey,
        policy: DimensionPolicy,
    ) -> Result<(), StoreInvocationError> {
        self.running()?;
        if !self.domain.owns_dimension(dimension) {
            return Err(self.reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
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
        dimension: StoreDimensionKey,
    ) -> Result<(u64, u64, u64), StoreInvocationError> {
        if !self.domain.owns_dimension(dimension) {
            return Err(self.reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
        runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.counters(dimension),
        )
    }

    /// Actual Vec allocation, logical capacity reservation and physical Internal clone/handle work.
    /// The returned owner remains live scratch; this method never classifies it as output.
    pub fn allocate_bytes(
        &mut self,
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        count: usize,
    ) -> Result<crate::retained::RetainedStorage<Vec<u8>>, StoreInvocationError> {
        self.running()?;
        if !self.domain.owns_phase(phase) {
            return Err(self.reject(StoreRuntimeError::ForeignPhaseDomain { phase }));
        }
        if !self.domain.owns_dimension(dimension) {
            return Err(self.reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
        let plan = CapacityPlan::for_type::<u8>(0, 0, count).map_err(|_| {
            self.reject(StoreRuntimeError::Build(
                StoreBuildError::capacity_envelope_violated(),
            ))
        })?;
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|_| self.reject(StoreRuntimeError::AccountingOverflow))?;
        self.checkpoint()?;
        let mut reservation =
            self.reserve_backing(phase, dimension, bytes, u64::from(bytes != 0))?;
        let failure = self.parts.ordinary.failure;
        let (values, capacity) = match try_allocate_vec::<u8>(plan) {
            Ok(values) => values,
            Err(cause) => {
                record(failure, PreparationFailureCode::domain(0x414c_4c4f));
                reservation.release_storage(());
                return Err(StoreRuntimeError::Build(cause));
            }
        };
        let actual_bytes = capacity as u64;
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
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O>, StoreRuntimeError> {
        let share_charges = self.parts.share_work.charges();
        let share_layout = match self.share_layout {
            Some(layout) => layout,
            None => {
                let layout = runtime_ledger(
                    self.parts.ordinary.failure,
                    self.parts
                        .work
                        .bind(share_charges.map(|(dimension, _)| dimension)),
                )?;
                self.share_layout = Some(layout);
                layout
            }
        };
        let charges = share_charges.map(|(_, amount)| amount);
        let work = &mut self.parts.work.work;
        let failure = self.parts.ordinary.failure;
        let execution_state = self.parts.ordinary.execution_state;
        let boundary = self.boundary;
        let result = crate::retained::reserve_exclusive_backing(
            &mut self.parts.ordinary.storage,
            self.parts.account,
            phase,
            dimension,
            bytes,
            allocations,
            || {
                let frame = share_layout
                    .admit_observed(work, charges, WorkLane::Internal)
                    .map_err(RetainedWriterError::Ledger)?;
                Ok(ActionHost {
                    work,
                    layout: share_layout,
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
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O>, StoreInvocationError> {
        if self.parts.ordinary.failure.get().is_some()
            || !matches!(
                self.parts.ordinary.execution_state.get(),
                StoreExecutionState::Running | StoreExecutionState::KnownError
            )
        {
            return Err(StoreRuntimeError::FallbackOnly);
        }
        if !self.domain.owns_phase(phase) {
            return Err(self.reject(StoreRuntimeError::ForeignPhaseDomain { phase }));
        }
        if !self.domain.owns_dimension(dimension) {
            return Err(self.reject(StoreRuntimeError::ForeignDimensionDomain { dimension }));
        }
        self.prescribed_exit_checkpoint()?;
        self.retain_backing(phase, dimension, bytes, allocations)
    }

    fn retain_backing(
        &mut self,
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O>, StoreInvocationError> {
        let mut reservation = self.reserve_backing(phase, dimension, bytes, allocations)?;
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
        reservation: &mut RetainedStoreReservation<O>,
        bytes: u64,
    ) -> Result<(), StoreInvocationError> {
        resize_store_reservation(
            &self.parts.ordinary.storage,
            self.parts.ordinary.failure,
            reservation,
            bytes,
        )
    }

    pub fn failure_storage(&mut self) -> StoreFailureStorage<'_, 'op, O, PP, U> {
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

    /// Catch inside the host guard: returned Err/EOF complete, extension panic does not.
    pub fn run_extension<T, const N: usize>(
        &mut self,
        layout: StoreInvocationLayout<'op, N>,
        amounts: [u64; N],
        control_cost: u16,
        action: impl FnOnce() -> T,
    ) -> Result<StoreExtensionResult<T>, StoreInvocationError> {
        self.before(control_cost)?;
        let frame = runtime_ledger(
            self.parts.ordinary.failure,
            layout
                .raw
                .admit_observed(&mut self.parts.work.work, amounts, WorkLane::Producer),
        )?;
        let mut host = ActionHost {
            work: &mut self.parts.work.work,
            layout: layout.raw,
            frame,
            admitted: amounts,
            failure: self.parts.ordinary.failure,
            execution_state: self.parts.ordinary.execution_state,
            boundary: self.boundary,
        };
        match catch_unwind(AssertUnwindSafe(action)) {
            Ok(value) => {
                runtime_ledger(self.parts.ordinary.failure, host.complete(amounts))?;
                runtime_ledger(self.parts.ordinary.failure, host.finish())?;
                self.completed(control_cost)?;
                Ok(StoreExtensionResult::Returned(value))
            }
            Err(payload) => {
                // Deliberately resolve before panic-payload disposal and concrete projection.
                runtime_ledger(self.parts.ordinary.failure, host.finish())?;
                self.stop_known_error();
                crate::control::discard_untrusted_panic_payload(payload);
                Ok(StoreExtensionResult::Panicked)
            }
        }
    }
}

struct RegionHost<'op, O, PP, U> {
    context: StoreInvocation<'op, O, PP, U>,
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
    fn new<O, PP, U>(context: &StoreInvocation<'op, O, PP, U>) -> Self {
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

impl<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit, L>
    RetainedStoreOperation<'inv, O, PP, U, L>
{
    /// Checks the original sticky execution gate without polling or admitting work.
    pub fn check_execution_running(&self) -> Result<(), StoreRuntimeError> {
        self.raw
            .loan()
            .check_execution_running()
            .map_err(map_execution_error)
    }

    /// Settles an unwind caught by the importer that owns the actual extension boundary.
    pub fn settle_importer_return(&self) {
        self.raw.loan().settle_importer_return();
    }

    /// Keeps a semantic rejection provisional until a trusted runtime cause is observed.
    pub fn record_requested_failure(&mut self, code: u32) {
        self.raw
            .loan_mut()
            .record_terminal_cause(PreparationFailureCode::domain(code));
    }

    /// Generative closed entry. No owning numeric permit or mutable invocation escapes.
    /// Known errors close without an additional poll; success has an explicit final checkpoint.
    pub fn with_exclusive_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.execute_region(None, RegionPolicy::Exclusive, body)
    }

    /// Ordinary root loans preserve the former loan's one entry checkpoint.
    pub fn with_root_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.execute_region(Some(boundary), RegionPolicy::RootLoan, body)
    }

    /// Lends host services; each service owns its actual polling and admission boundary.
    pub fn with_service_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self
            .raw
            .loan_mut()
            .service_parts()
            .map_err(map_execution_error)?;
        let context = bind_invocation_context(parts, &self.domain, Some(boundary))?;
        execute_invocation_region(context, RegionPolicy::Service, body)
    }

    /// A host checkpoint or admission does not need an execution region or storage view.
    pub fn admit_service_work<const N: usize>(
        &mut self,
        dimensions: [StoreDimensionKey; N],
        amounts: [u64; N],
    ) -> Result<(), StoreRuntimeError> {
        let hints =
            dimensions.map(|key| usize::try_from(key.local_id().get() - 1).unwrap_or(usize::MAX));
        self.raw
            .loan_mut()
            .admit_service_work(dimensions, amounts, hints)
            .map_err(map_execution_error)
    }

    fn execute_region<R, E: From<StoreInvocationError>>(
        &mut self,
        boundary: Option<&StoreImporterBoundary>,
        policy: RegionPolicy,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let context = self.invocation_context(boundary)?;
        execute_invocation_region(context, policy, body)
    }

    pub(in crate::concrete_store) fn invocation_context<'op>(
        &'op mut self,
        boundary: Option<&'op StoreImporterBoundary>,
    ) -> Result<StoreInvocation<'op, O, PP, U>, StoreRuntimeError> {
        let parts = self
            .raw
            .loan_mut()
            .exclusive_parts()
            .map_err(map_execution_error)?;
        bind_invocation_context(parts, &self.domain, boundary)
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> DirectStoreOperation<O, PP, U> {
    /// Admits bounded session storage before the first control or extension callback.
    pub fn reserve_initial_storage(
        &mut self,
        phase: StorePhaseKey,
        dimension: StoreDimensionKey,
        bytes: u64,
        allocations: u64,
    ) -> Result<RetainedStoreReservation<O>, StoreRuntimeError> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(map_execution_error)?;
        let mut context = bind_invocation_context(
            parts,
            self.domain.as_ref().expect("original direct domain"),
            None,
        )?;
        context.retain_backing(phase, dimension, bytes, allocations)
    }

    /// Lends the existing numeric execution without constructing a publication baseline.
    pub fn with_exclusive_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(map_execution_error)?;
        execute_store_parts(
            parts,
            self.domain.as_ref().expect("original direct domain"),
            body,
        )
    }

    pub fn with_root_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(map_execution_error)?;
        let context = bind_invocation_context(
            parts,
            self.domain.as_ref().expect("original direct domain"),
            Some(boundary),
        )?;
        execute_invocation_region(context, RegionPolicy::RootLoan, body)
    }

    pub fn with_service_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .service_parts()
            .map_err(map_execution_error)?;
        let context = bind_invocation_context(
            parts,
            self.domain.as_ref().expect("original direct domain"),
            Some(boundary),
        )?;
        execute_invocation_region(context, RegionPolicy::Service, body)
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit, L>
    BoundStoreOperation<'_, '_, O, PP, U, L>
{
    /// Runs client prework through the same region host used after retained attachment.
    pub fn with_exclusive_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let context = self.invocation_context()?;
        execute_invocation_region(context, RegionPolicy::Exclusive, body)
    }

    /// Borrows the original dormant numeric root at the importer boundary.
    pub fn with_root_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self.raw.exclusive_parts().map_err(map_execution_error)?;
        let context = bind_invocation_context(parts, &self.domain, Some(boundary))?;
        execute_invocation_region(context, RegionPolicy::RootLoan, body)
    }

    /// Dormant services retain their own admission and polling frontiers.
    pub fn with_service_execution<R, E: From<StoreInvocationError>>(
        &mut self,
        boundary: &StoreImporterBoundary,
        body: impl for<'op> FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let parts = self.raw.service_parts().map_err(map_execution_error)?;
        let context = bind_invocation_context(parts, &self.domain, Some(boundary))?;
        execute_invocation_region(context, RegionPolicy::Service, body)
    }

    pub(in crate::concrete_store) fn invocation_context(
        &mut self,
    ) -> Result<StoreInvocation<'_, O, PP, U>, StoreRuntimeError> {
        let parts = self.raw.exclusive_parts().map_err(map_execution_error)?;
        bind_invocation_context(parts, &self.domain, None)
    }
}

fn bind_invocation_context<'op, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
    parts: ExclusiveOperationParts<'op, O, StorePhaseKey, PP, U, StoreDimensionKey>,
    domain: &'op StoreKeyDomain,
    boundary: Option<&'op StoreImporterBoundary>,
) -> Result<StoreInvocation<'op, O, PP, U>, StoreRuntimeError> {
    Ok(StoreInvocation {
        parts,
        domain,
        share_layout: None,
        boundary,
        brand: PhantomData,
        local: PhantomData,
    })
}

pub(in crate::concrete_store) fn execute_store_parts<'op, O, PP, U, R, E>(
    parts: ExclusiveOperationParts<'op, O, StorePhaseKey, PP, U, StoreDimensionKey>,
    domain: &'op StoreKeyDomain,
    body: impl for<'region> FnOnce(&mut StoreInvocation<'region, O, PP, U>) -> Result<R, E>,
) -> Result<R, E>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    E: From<StoreInvocationError>,
{
    let context = bind_invocation_context(parts, domain, None)?;
    execute_invocation_region(context, RegionPolicy::Exclusive, body)
}

fn execute_invocation_region<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    R,
    E: From<StoreInvocationError>,
>(
    context: StoreInvocation<'op, O, PP, U>,
    policy: RegionPolicy,
    body: impl FnOnce(&mut StoreInvocation<'op, O, PP, U>) -> Result<R, E>,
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
