//! Reusable scalar actions whose callback and returned fact have no owned destructor.

use super::*;

struct CopyUnitHost<'a> {
    work: ObservedWork<'a>,
    failure: &'a Cell<Option<PreparationFailureCode>>,
    execution_state: &'a Cell<StoreExecutionState>,
    boundary: Option<&'a StoreImporterBoundary>,
    armed: bool,
}

impl Drop for CopyUnitHost<'_> {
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
    pub(in crate::concrete_store) fn run_copy_unit<R: Copy>(
        &mut self,
        position: usize,
        max_cost: u16,
        action: impl FnOnce() -> R + Copy,
    ) -> Result<R, StoreRuntimeError<D>> {
        self.before_metered_action(max_cost)?;
        let work = runtime_ledger(
            self.parts.ordinary.failure,
            self.parts.work.work.admit_observed(position, 1),
        )?;
        let mut host = CopyUnitHost {
            work,
            failure: self.parts.ordinary.failure,
            execution_state: self.parts.ordinary.execution_state,
            boundary: self.boundary,
            armed: true,
        };
        // No inner catch or callback disposal: the lexical host owns unwind state, and both
        // captures and returned facts are Copy. The planning host retains the outer catch.
        let value = action();
        host.work.complete_all();
        host.armed = false;
        drop(host);
        self.completed_metered_action(max_cost)?;
        Ok(value)
    }
}
