//! Short loans of the actual coordinator control, ledger, and progress fields.

use super::{
    CoordinatorControlState, FinalProgress, OperationPollCheckpoint, OperationProgressFields,
    ProgressRows, PublicationCause,
};
use crate::OperationOwner;
use crate::control::{ControlCause, ProgressPhase, ProgressUnit};
use crate::ledger::LedgerView;
use std::fmt;

pub(crate) struct CoordinatorView<'op, O, PP, U, D> {
    control_state: &'op mut CoordinatorControlState<PP, U, D>,
    ledger: LedgerView<'op, O, D>,
    progress: ProgressRows<'op, PP, U>,
}

type CoordinatorParts<'op, O, PP, U, D> = (
    OperationPollCheckpoint<'op, PP, U>,
    OperationProgressFields<'op, PP, U>,
    LedgerView<'op, O, D>,
);

impl<'op, O, PP, U, D> CoordinatorView<'op, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug,
{
    pub(super) fn new(
        control_state: &'op mut CoordinatorControlState<PP, U, D>,
        ledger: LedgerView<'op, O, D>,
        progress: ProgressRows<'op, PP, U>,
    ) -> Self {
        Self {
            control_state,
            ledger,
            progress,
        }
    }

    pub(crate) fn ledger_mut(&mut self) -> &mut LedgerView<'op, O, D> {
        &mut self.ledger
    }

    pub(crate) fn poll(&mut self) -> Result<(), ControlCause> {
        self.control_state.poll()
    }

    pub(crate) fn recorded_control_cause(&self) -> Option<ControlCause> {
        self.control_state.recorded_control_cause()
    }

    pub(crate) fn try_prepare_terminal_control(
        &mut self,
        final_progress: FinalProgress<PP, U>,
    ) -> Result<(), PublicationCause<D>> {
        self.control_state.try_prepare_terminal_control(
            &mut self.ledger,
            self.progress.reborrow(),
            final_progress,
        )
    }

    pub(crate) fn close_for_terminal_extraction(&mut self) -> Result<(), PublicationCause<D>> {
        self.control_state
            .close_for_terminal_extraction(&mut self.ledger)
    }

    pub(crate) fn into_exclusive_progress_and_ledger(self) -> CoordinatorParts<'op, O, PP, U, D> {
        let (poll, progress) = self.control_state.split_progress(self.progress);
        (poll, progress, self.ledger)
    }
}
