//! Short disjoint loans of the invocation's actual execution and control state.

use super::*;
use crate::coordinator::CoordinatorView;
use crate::ledger::LedgerReadView;

pub(crate) struct InvocationLifecycle {
    pub(crate) sticky_terminal_cause: Cell<Option<PreparationFailureCode>>,
    pub(super) control_action_debt: Cell<u16>,
    pub(crate) execution_state: Cell<StoreExecutionState>,
}

impl InvocationLifecycle {
    pub(crate) fn new() -> Self {
        Self {
            sticky_terminal_cause: Cell::new(None),
            control_action_debt: Cell::new(0),
            execution_state: Cell::new(StoreExecutionState::Running),
        }
    }

    pub(crate) fn record_terminal_gate<D>(
        &self,
        result: Result<(), PublicationCause<D>>,
    ) -> Option<ControlCause> {
        match result {
            Ok(()) => None,
            Err(PublicationCause::Control(cause)) => {
                record_terminal_cause_with_precedence(
                    &self.sticky_terminal_cause,
                    PreparationFailureCode::from_control(&cause),
                );
                Some(cause)
            }
            Err(PublicationCause::Ledger(_)) => {
                record_terminal_cause_with_precedence(
                    &self.sticky_terminal_cause,
                    PreparationFailureCode::ledger(),
                );
                None
            }
        }
    }

    pub(crate) fn preflight_exclusive<O, D: Copy>(
        &self,
        recorded: impl FnOnce() -> Option<ControlCause>,
        ledger: LedgerReadView<'_, O, D>,
    ) -> Result<(), ExecutionError<D>> {
        check_execution_state(&self.sticky_terminal_cause, &self.execution_state, recorded)?;
        ledger.check_work_quiescent().map_err(|cause| {
            record_terminal_cause_with_precedence(
                &self.sticky_terminal_cause,
                PreparationFailureCode::ledger(),
            );
            ExecutionError::Ledger(cause)
        })
    }
}

pub(crate) struct OperationInvocationView<'loan, O, PP, U, D> {
    coordinator: CoordinatorView<'loan, O, PP, U, D>,
    lifecycle: &'loan mut InvocationLifecycle,
}

impl<'loan, O, PP, U, D> OperationInvocationView<'loan, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug,
{
    pub(crate) fn new(
        coordinator: CoordinatorView<'loan, O, PP, U, D>,
        lifecycle: &'loan mut InvocationLifecycle,
    ) -> Self {
        Self {
            coordinator,
            lifecycle,
        }
    }

    pub(crate) fn close_terminal_owners(&mut self) -> Option<ControlCause> {
        let result = self.coordinator.close_for_terminal_extraction();
        self.lifecycle.record_terminal_gate(result)
    }

    pub(crate) fn into_exclusive_parts(
        self,
    ) -> Result<ExclusiveOperationParts<'loan, O, PP, U, D>, ExecutionError<D>> {
        self.into_execution_parts(false)
    }

    pub(crate) fn admit_service_work<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), ExecutionError<D>> {
        check_service_state(
            &self.lifecycle.sticky_terminal_cause,
            &self.lifecycle.execution_state,
            || self.coordinator.recorded_control_cause(),
        )?;
        let result = (|| {
            self.coordinator
                .ledger_mut()
                .ensure_work_open()
                .map_err(|cause| {
                    record_terminal_cause_with_precedence(
                        &self.lifecycle.sticky_terminal_cause,
                        PreparationFailureCode::ledger(),
                    );
                    ExecutionError::Ledger(cause)
                })?;
            self.coordinator
                .ledger_mut()
                .validate_positions(positions)
                .map_err(|cause| {
                    record_terminal_cause_with_precedence(
                        &self.lifecycle.sticky_terminal_cause,
                        PreparationFailureCode::ledger(),
                    );
                    ExecutionError::Ledger(cause)
                })?;
            self.coordinator.poll().map_err(|cause| {
                record_terminal_cause_with_precedence(
                    &self.lifecycle.sticky_terminal_cause,
                    PreparationFailureCode::from_control(&cause),
                );
                ExecutionError::Control(cause)
            })?;
            self.lifecycle.control_action_debt.set(0);
            self.coordinator
                .ledger_mut()
                .charge_attempted(positions, amounts)
                .map_err(|cause| {
                    record_terminal_cause_with_precedence(
                        &self.lifecycle.sticky_terminal_cause,
                        PreparationFailureCode::ledger(),
                    );
                    ExecutionError::Ledger(cause)
                })
        })();
        if result.is_err() {
            StoreExecutionState::stop(
                &self.lifecycle.execution_state,
                StoreExecutionState::KnownError,
            );
        }
        result
    }

    pub(crate) fn into_service_parts(
        self,
    ) -> Result<ExclusiveOperationParts<'loan, O, PP, U, D>, ExecutionError<D>> {
        self.into_execution_parts(true)
    }

    fn into_execution_parts(
        self,
        service: bool,
    ) -> Result<ExclusiveOperationParts<'loan, O, PP, U, D>, ExecutionError<D>> {
        let (poll, progress, ledger) = self.coordinator.into_exclusive_progress_and_ledger();
        let parts = if service {
            ledger.into_service()
        } else {
            ledger.into_exclusive()
        };
        let (work, storage) = parts.map_err(|cause| {
            record_terminal_cause_with_precedence(
                &self.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::ledger(),
            );
            ExecutionError::Ledger(cause)
        })?;
        Ok(ExclusiveOperationParts {
            work,
            progress,
            ordinary: ExecutionOrdinaryStorage {
                storage,
                poll,
                failure: &self.lifecycle.sticky_terminal_cause,
                debt: &self.lifecycle.control_action_debt,
                execution_state: &self.lifecycle.execution_state,
            },
        })
    }
}
