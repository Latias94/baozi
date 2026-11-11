//! One invocation owns execution, final control, and its retained snapshot.

use super::{
    AccountPoisonReason, CanonicalLineageAuthority, FinalizationContainmentError,
    PhysicalStorageAccount, PreparationFailureClass, PreparationFailureCode,
    RetainedHandleSharePlan, RetainedWriterError,
};
use crate::coordinator::{OperationCoordinator, OperationPollCheckpoint};
#[cfg(test)]
use crate::ledger::{DimensionPolicy, DimensionSnapshot};
use crate::ledger::{LedgerCause, LedgerLimits, LiveReservation};
use crate::{
    ControlCause, FinalProgress, OperationControl, OperationOwner, ProgressPhase, ProgressUnit,
    PublicationCause,
};
use std::cell::Cell;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

mod direct;
pub(crate) use direct::{DirectOperation, DirectOperationFinished};
mod execution;
pub(crate) use execution::{
    ExecutionError, ExecutionOrdinaryStorage, check_execution_state, check_service_state,
    poll_execution,
};
mod invocation;
use invocation::{InvocationLifecycle, OperationInvocationView};

/// Execution has stopped independently of the owner's eventual terminal classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreExecutionState {
    Running,
    KnownError,
    IncompleteSuccess,
    UnwindPending,
}

impl StoreExecutionState {
    pub(crate) const ABANDONED: u32 = 0x4558_4142;

    pub(crate) fn stop(slot: &Cell<Self>, reason: Self) {
        if slot.get() == Self::Running {
            slot.set(reason);
        }
    }

    pub(crate) fn settle_caught_unwind(
        slot: &Cell<Self>,
        failure: &Cell<Option<PreparationFailureCode>>,
    ) {
        if slot.get() == Self::UnwindPending {
            record_terminal_cause_with_precedence(
                failure,
                PreparationFailureCode::product_graph(Self::ABANDONED),
            );
        }
    }
}

pub(crate) struct ExclusiveOperationParts<'op, O, P, PP, U, D> {
    pub(crate) work: crate::ledger::ExclusiveWork<'op, D>,
    pub(crate) ordinary: ExecutionOrdinaryStorage<'op, O, P, PP, U, D>,
    pub(crate) progress: crate::coordinator::OperationProgressFields<'op, PP, U>,
    pub(crate) account: &'op PhysicalStorageAccount,
    pub(crate) share_work: RetainedHandleSharePlan<D>,
}

/// One checked weighted-debt calculation for the exclusive runner and migration adapters.
/// Err is an invalid action cost; None means a full checkpoint is required first.
pub(crate) fn checked_action_debt(current: u16, cost: u16) -> Result<Option<u16>, ()> {
    if cost == 0 || usize::from(cost) > crate::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS {
        return Err(());
    }
    Ok(current
        .checked_add(cost)
        .filter(|next| usize::from(*next) <= crate::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS))
}

pub(crate) const ORDINARY_WORK_PERMIT_ABANDONED_CODE: u32 = 0x4f57_5041;

/// Invocation authority shared by every retained lifecycle stage, independently of its payloads.
pub(crate) struct OperationInvocation<O, P, PP, U, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Ord + fmt::Debug,
{
    pub(super) coordinator: OperationCoordinator<O, P, PP, U, D>,
    lifecycle: InvocationLifecycle,
}

impl<O, P, PP, U, D> OperationInvocation<O, P, PP, U, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Ord + fmt::Debug,
{
    fn preflight_exclusive(&self) -> Result<(), ExecutionError<D>> {
        self.lifecycle.preflight_exclusive(
            || self.coordinator.recorded_control_cause(),
            self.coordinator.retained_ledger().as_read(),
        )
    }

    fn borrow_exclusive_parts<'loan>(
        &'loan mut self,
        account: &'loan PhysicalStorageAccount,
        share_work: RetainedHandleSharePlan<D>,
    ) -> Result<ExclusiveOperationParts<'loan, O, P, PP, U, D>, ExecutionError<D>> {
        self.view().into_exclusive_parts(account, share_work)
    }

    fn view(&mut self) -> OperationInvocationView<'_, O, P, PP, U, D> {
        OperationInvocationView::new(self.coordinator.view(), &mut self.lifecycle)
    }
}

/// Records the first trusted terminal cause while keeping a requested cause provisional.
///
/// A requested semantic cause remains authoritative only until the operation observes its first
/// trusted runtime failure. Once Control, ProductGraph, or Ledger is recorded, later causes cannot
/// replace it.
pub(crate) fn record_terminal_cause_with_precedence(
    slot: &Cell<Option<PreparationFailureCode>>,
    cause: PreparationFailureCode,
) {
    match slot.get() {
        None => slot.set(Some(cause)),
        Some(existing)
            if existing.class() == PreparationFailureClass::Requested
                && cause.class() != PreparationFailureClass::Requested =>
        {
            slot.set(Some(cause));
        }
        Some(_) => {}
    }
}
