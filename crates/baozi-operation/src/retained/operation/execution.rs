//! Disjoint invocation capabilities for repeated library execution.

use super::{
    ControlCause, LedgerCause, LiveReservation, OperationOwner, OperationPollCheckpoint,
    PreparationFailureClass, PreparationFailureCode, StoreExecutionState, checked_action_debt,
    record_terminal_cause_with_precedence,
};
use crate::ledger::{ExclusiveStorage, WorkEntry, validate_storage_position};
use std::{cell::Cell, fmt};

#[derive(Debug)]
pub(crate) enum ExecutionError<D> {
    Control(ControlCause),
    Ledger(LedgerCause<D>),
    Stopped,
}

pub(crate) struct ExecutionOrdinaryStorage<'b, O, D> {
    pub(crate) storage: ExclusiveStorage<'b, O, D>,
    pub(crate) poll: OperationPollCheckpoint<'b>,
    pub(crate) failure: &'b Cell<Option<PreparationFailureCode>>,
    pub(crate) debt: &'b Cell<u16>,
    pub(crate) execution_state: &'b Cell<StoreExecutionState>,
}

pub(crate) struct ExecutionActionControl<'b> {
    poll: OperationPollCheckpoint<'b>,
    pub(crate) failure: &'b Cell<Option<PreparationFailureCode>>,
    debt: &'b Cell<u16>,
    execution_state: &'b Cell<StoreExecutionState>,
}

fn preserve_ledger<T, D>(
    failure: &Cell<Option<PreparationFailureCode>>,
    result: Result<T, LedgerCause<D>>,
) -> Result<T, ExecutionError<D>> {
    result.map_err(|cause| {
        record_terminal_cause_with_precedence(failure, PreparationFailureCode::ledger());
        ExecutionError::Ledger(cause)
    })
}

fn ensure_running<D>(
    failure: &Cell<Option<PreparationFailureCode>>,
) -> Result<(), ExecutionError<D>> {
    if failure.get().is_some() {
        Err(ExecutionError::Stopped)
    } else {
        Ok(())
    }
}

pub(crate) fn check_execution_state<D>(
    failure: &Cell<Option<PreparationFailureCode>>,
    state: &Cell<StoreExecutionState>,
    recorded: impl FnOnce() -> Option<ControlCause>,
) -> Result<(), ExecutionError<D>> {
    StoreExecutionState::settle_caught_unwind(state, failure);
    check_service_state(failure, state, recorded)
}

pub(crate) fn check_service_state<D>(
    failure: &Cell<Option<PreparationFailureCode>>,
    state: &Cell<StoreExecutionState>,
    recorded: impl FnOnce() -> Option<ControlCause>,
) -> Result<(), ExecutionError<D>> {
    if failure.get().is_some() || state.get() != StoreExecutionState::Running {
        return Err(recorded().map_or(ExecutionError::Stopped, ExecutionError::Control));
    }
    Ok(())
}

pub(crate) fn check_failure_storage_state<D>(
    failure: &Cell<Option<PreparationFailureCode>>,
    state: &Cell<StoreExecutionState>,
    recorded: impl FnOnce() -> Option<ControlCause>,
) -> Result<(), ExecutionError<D>> {
    if !matches!(
        state.get(),
        StoreExecutionState::Running | StoreExecutionState::KnownError
    ) || failure
        .get()
        .is_some_and(|cause| cause.class() != PreparationFailureClass::Requested)
    {
        return Err(recorded().map_or(ExecutionError::Stopped, ExecutionError::Control));
    }
    Ok(())
}

pub(crate) fn poll_execution<D>(
    poll: &mut OperationPollCheckpoint<'_>,
    failure: &Cell<Option<PreparationFailureCode>>,
    debt: &Cell<u16>,
) -> Result<(), ExecutionError<D>> {
    if failure.get().is_some() {
        return Err(poll
            .recorded_control_cause()
            .map_or(ExecutionError::Stopped, ExecutionError::Control));
    }
    poll.poll().map_err(|cause| {
        record_terminal_cause_with_precedence(
            failure,
            PreparationFailureCode::from_control(&cause),
        );
        ExecutionError::Control(cause)
    })?;
    debt.set(0);
    Ok(())
}

impl<'op, O: OperationOwner, D: Copy + fmt::Debug> ExecutionOrdinaryStorage<'op, O, D> {
    pub(crate) fn action_control(&mut self) -> ExecutionActionControl<'_> {
        ExecutionActionControl {
            poll: self.poll.reborrow(),
            failure: self.failure,
            debt: self.debt,
            execution_state: self.execution_state,
        }
    }

    pub(crate) fn checkpoint(&mut self) -> Result<(), ExecutionError<D>> {
        self.action_control().checkpoint()
    }
    pub(crate) fn running(&self) -> Result<(), ExecutionError<D>> {
        check_execution_state(self.failure, self.execution_state, || {
            self.poll.recorded_control_cause()
        })
    }
    pub(crate) fn before_action(&mut self, max_cost: u16) -> Result<(), ExecutionError<D>> {
        self.action_control().before_action(max_cost)
    }
    pub(crate) fn completed_action(&mut self, max_cost: u16) -> Result<(), ExecutionError<D>> {
        self.action_control().completed_action(max_cost)
    }
    pub(crate) fn reserve(
        &mut self,
        work_rows: &[WorkEntry<D>],
        dimension: usize,
        bytes: u64,
    ) -> Result<LiveReservation<O, D>, ExecutionError<D>> {
        preserve_ledger(
            self.failure,
            validate_storage_position(work_rows, dimension),
        )?;
        self.checkpoint()?;
        preserve_ledger(
            self.failure,
            self.storage.reserve(work_rows, dimension, bytes),
        )
    }
}

impl ExecutionActionControl<'_> {
    pub(crate) fn checkpoint<D>(&mut self) -> Result<(), ExecutionError<D>> {
        check_execution_state(self.failure, self.execution_state, || {
            self.poll.recorded_control_cause()
        })?;
        poll_execution(&mut self.poll, self.failure, self.debt)
    }

    pub(crate) fn before_action<D>(&mut self, max_cost: u16) -> Result<(), ExecutionError<D>> {
        if self.failure.get().is_some() {
            return Err(self
                .poll
                .recorded_control_cause()
                .map_or(ExecutionError::Stopped, ExecutionError::Control));
        }
        ensure_running(self.failure)?;
        match checked_action_debt(self.debt.get(), max_cost) {
            Err(()) => return self.reject_action_cost(),
            Ok(None) => self.checkpoint()?,
            Ok(Some(_)) => {}
        }
        Ok(())
    }
    pub(crate) fn completed_action<D>(&mut self, max_cost: u16) -> Result<(), ExecutionError<D>> {
        match checked_action_debt(self.debt.get(), max_cost) {
            Ok(Some(next)) => {
                self.debt.set(next);
                Ok(())
            }
            Err(()) | Ok(None) => self.reject_action_cost(),
        }
    }
    fn reject_action_cost<D>(&self) -> Result<(), ExecutionError<D>> {
        record_terminal_cause_with_precedence(
            self.failure,
            PreparationFailureCode::product_graph(0x4143_4f53),
        );
        Err(ExecutionError::Stopped)
    }
}
