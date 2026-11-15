//! Allocation-bound storage and one consuming invocation for immutable Scene data.

mod allocation;
mod evidence;
mod final_owner;
pub(crate) mod operation;

pub(crate) use allocation::RetainedAllocationError;
pub use allocation::{RetainedStorage, SharedRetainedStorage};
pub(crate) use evidence::{PreparationFailureClass, PreparationFailureCode};
pub(crate) use operation::{
    ExclusiveOperationParts, ExecutionError, ExecutionOrdinaryStorage, InvocationLifecycle,
    ORDINARY_WORK_PERMIT_ABANDONED_CODE, OperationInvocationView, StoreExecutionState,
    check_execution_state, check_failure_storage_state, check_service_state, checked_action_debt,
    poll_execution, record_terminal_cause_with_precedence,
};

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
fn take_injected_final_owner_allocation_failure() -> bool {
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
