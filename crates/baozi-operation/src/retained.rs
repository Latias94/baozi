//! Physical storage and one consuming numerical invocation for retained Scene data.

mod account;
mod allocation;
mod evidence;
mod final_owner;
pub(crate) mod operation;
mod operation_start;
mod physical;
mod typed_output;

pub use account::{
    AccountPoisonEvidence, AccountPoisonReason, AccountPoisoned, FinalizationContainmentError,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountFactorySnapshot,
    PhysicalStorageAccountLimits, PhysicalStorageAccountSnapshot, PhysicalStorageLimitError,
};
use account::{
    AdmissionCharge, AdmissionError, CounterState, lock_recovering_poison, release, release_locked,
    try_admit, try_admit_locked,
};
use allocation::{
    AdmissionLease, AdmissionOwner, FinalOwnerReleaseOutcome, RetainedLeaseGuard, RetainedSetId,
    map_retained_admission_error, try_next_retained_set_id,
};
pub(crate) use allocation::{RetainedAllocationError, RetainedStorageLease};
pub use allocation::{RetainedStorage, SharedRetainedStorage};
pub(crate) use evidence::{PreparationFailureClass, PreparationFailureCode};
use final_owner::{
    FinalOwnerAllocation, FinalOwnerAllocationError, FinalOwnerInnerDrop,
    unreachable_final_owner_state,
};
pub(crate) use operation::{
    DirectOperation, DirectOperationFinished, ExclusiveOperationParts, ExecutionError,
    ExecutionOrdinaryStorage, ORDINARY_WORK_PERMIT_ABANDONED_CODE, StoreExecutionState,
    check_execution_state, check_service_state, checked_action_debt, poll_execution,
    record_terminal_cause_with_precedence,
};
pub(crate) use operation_start::RetainedWriterError;
use operation_start::map_account_action_admission_error;
pub use physical::{
    PhysicalStorageAccount, PhysicalStorageAccountCreateError, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryCreateError,
};
pub use typed_output::StoreOutputLineage;

use crate::OperationOwner;
use crate::control::discard_untrusted_panic_payload;
use std::fmt;
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard};
use triomphe::{Arc, UniqueArc};

#[cfg(test)]
use allocation::{MAX_RETAINED_INLINE_BYTES, test_retained_set_id_requests};
#[cfg(test)]
use physical::{AccountActionAdmissionError, AccountControlInner, PendingRetainedRollback};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CanonicalLineageAuthority {
    Fresh,
    TypedDerived { source_set: RetainedSetId },
}

impl CanonicalLineageAuthority {
    pub(super) const fn fresh() -> Self {
        Self::Fresh
    }
}

/// Destroys host-owned backing before releasing its physical charge.
/// Returns false only when the physical counter release remains unverified.
pub(crate) fn release_owned_storage<T>(lease: RetainedStorageLease, value: T) -> bool {
    matches!(
        lease.bind(value).release_before_attribution(),
        FinalOwnerReleaseOutcome::Clean
    )
}

/// The logical reservation and its corresponding admitted physical lease.
type RetainedStorageAdmission<O, D> = (crate::ledger::LiveReservation<O, D>, RetainedStorageLease);

/// Reserves logical storage and its corresponding physical backing under the account action gate.
pub(crate) fn reserve_exclusive_backing<O, D>(
    storage: &mut crate::ledger::ExclusiveStorage<'_, O, D>,
    account: &PhysicalStorageAccount,
    dimension: usize,
    bytes: u64,
    allocations: u64,
) -> Result<RetainedStorageAdmission<O, D>, RetainedWriterError<D>>
where
    O: OperationOwner,
    D: Copy + fmt::Debug,
{
    let preflight = account
        .try_begin_account_preflight()
        .map_err(RetainedWriterError::AccountPoisoned)?;
    let reservation = storage
        .reserve(dimension, bytes)
        .map_err(RetainedWriterError::Ledger)?;
    let action = preflight
        .admit_action()
        .map_err(map_account_action_admission_error)?;
    let mut admission = account
        .try_admit_retained_after_action(action, AdmissionCharge::new(bytes, allocations))
        .map_err(RetainedWriterError::Physical)?;
    Ok((
        reservation,
        RetainedStorageLease::from_admission(&mut admission),
    ))
}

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

#[cfg(test)]
mod tests;
