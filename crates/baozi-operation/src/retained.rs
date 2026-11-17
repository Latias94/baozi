//! Allocation-bound storage and one consuming invocation for immutable Scene data.

mod evidence;
pub(crate) mod operation;
mod storage;

pub(crate) use evidence::{PreparationFailureClass, PreparationFailureCode};
pub(crate) use operation::{
    ExclusiveOperationParts, ExecutionActionControl, ExecutionError, ExecutionOrdinaryStorage,
    InvocationLifecycle, OperationInvocationView, StoreExecutionState, UNFINISHED_ACTION_CODE,
    check_execution_state, check_failure_storage_state, check_service_state, poll_execution,
    record_terminal_cause_with_precedence,
};
pub use storage::RetainedStorage;

#[cfg(test)]
thread_local! {
    static FAIL_FINAL_OWNER_ALLOCATION_AFTER: std::cell::Cell<Option<usize>> = const {
        std::cell::Cell::new(None)
    };
}

#[cfg(test)]
pub(crate) fn fail_next_final_owner_allocation() {
    fail_final_owner_allocation_after(0);
}

#[cfg(test)]
fn fail_final_owner_allocation_after(skipped_allocations: usize) {
    FAIL_FINAL_OWNER_ALLOCATION_AFTER.with(|remaining| remaining.set(Some(skipped_allocations)));
}

#[cfg(test)]
pub(crate) fn take_injected_final_owner_allocation_failure() -> bool {
    FAIL_FINAL_OWNER_ALLOCATION_AFTER.with(|remaining| match remaining.get() {
        None => false,
        Some(0) => {
            remaining.set(None);
            true
        }
        Some(count) => {
            remaining.set(Some(count - 1));
            false
        }
    })
}
