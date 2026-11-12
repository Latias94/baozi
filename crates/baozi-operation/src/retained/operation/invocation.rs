//! Short disjoint loans of the invocation's actual execution and control state.

use super::*;
use crate::coordinator::CoordinatorView;
use crate::ledger::LedgerReadView;

pub(super) struct InvocationLifecycle {
    pub(super) sticky_terminal_cause: Cell<Option<PreparationFailureCode>>,
    pub(super) control_action_debt: Cell<u16>,
    pub(super) execution_state: Cell<StoreExecutionState>,
    canonical_lineage: CanonicalLineageAuthority,
}

impl InvocationLifecycle {
    pub(super) fn new(canonical_lineage: CanonicalLineageAuthority) -> Self {
        Self {
            sticky_terminal_cause: Cell::new(None),
            control_action_debt: Cell::new(0),
            execution_state: Cell::new(StoreExecutionState::Running),
            canonical_lineage,
        }
    }

    pub(super) fn bind_output_source<D>(
        &mut self,
        account: &PhysicalStorageAccount,
        source: &super::super::StoreOutputLineage,
    ) -> Result<(), RetainedWriterError<D>> {
        self.canonical_lineage = source
            .bind_source(account, self.canonical_lineage)
            .inspect_err(|_| {
                record_terminal_cause_with_precedence(
                    &self.sticky_terminal_cause,
                    PreparationFailureCode::product_graph(0x444f_0003),
                );
            })?;
        Ok(())
    }

    pub(super) fn record_terminal_gate<D>(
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

    pub(super) fn preflight_exclusive<O, D: Copy>(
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

pub(super) struct OperationInvocationView<'loan, O, PP, U, D> {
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
    pub(super) fn new(
        coordinator: CoordinatorView<'loan, O, PP, U, D>,
        lifecycle: &'loan mut InvocationLifecycle,
    ) -> Self {
        Self {
            coordinator,
            lifecycle,
        }
    }

    pub(super) fn close_terminal_owners(&mut self) -> Option<ControlCause> {
        let result = self.coordinator.close_for_terminal_extraction();
        self.lifecycle.record_terminal_gate(result)
    }

    pub(crate) fn into_exclusive_parts(
        self,
        account: &'loan PhysicalStorageAccount,
        share_work: RetainedHandleSharePlan,
    ) -> Result<ExclusiveOperationParts<'loan, O, PP, U, D>, ExecutionError<D>> {
        self.into_execution_parts(account, share_work, false)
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
        account: &'loan PhysicalStorageAccount,
        share_work: RetainedHandleSharePlan,
    ) -> Result<ExclusiveOperationParts<'loan, O, PP, U, D>, ExecutionError<D>> {
        self.into_execution_parts(account, share_work, true)
    }

    fn into_execution_parts(
        self,
        account: &'loan PhysicalStorageAccount,
        share_work: RetainedHandleSharePlan,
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
            account,
            share_work,
        })
    }
}
