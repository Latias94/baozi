//! Physical storage and one consuming numerical invocation for retained Scene data.

#![allow(
    clippy::result_large_err,
    reason = "bounded poison snapshots stay inline so containment never needs a failure-path allocation"
)]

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
use operation_start::map_account_action_admission_error;
pub(crate) use operation_start::{AdmittedShareWork, RetainedHandleSharePlan, RetainedWriterError};
use physical::RetainedShareAdmissionError;
pub use physical::{
    PhysicalStorageAccount, PhysicalStorageAccountCreateError, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryCreateError,
};
pub use typed_output::StoreOutputLineage;

use crate::OperationOwner;
use crate::control::discard_untrusted_panic_payload;
use crate::ledger::LedgerCause;
use std::fmt;
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard};
use triomphe::{Arc, UniqueArc};

#[cfg(test)]
use allocation::{MAX_RETAINED_INLINE_BYTES, test_retained_set_id_requests};
#[cfg(test)]
use physical::{
    AccountActionAdmissionError, AccountControlInner, AdmittedRetainedShareWork,
    PendingRetainedRollback,
};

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

pub(crate) fn release_owned_storage<T>(lease: RetainedStorageLease, value: T) -> bool {
    matches!(
        lease.bind(value).release_before_attribution(),
        FinalOwnerReleaseOutcome::Clean
    )
}

/// The logical reservation and its corresponding admitted physical lease.
type RetainedStorageAdmission<O, P, D> = (
    crate::ledger::LiveReservation<O, P, D>,
    RetainedStorageLease,
);

/// The split work owner uses the existing logical/physical admission and share executor.
/// `admit_share` is a crate-owned numeric transaction, never an extension callback.
pub(crate) fn reserve_exclusive_backing<O, P, D, W>(
    storage: &mut crate::ledger::ExclusiveStorage<'_, O, P, D>,
    account: &PhysicalStorageAccount,
    phase: P,
    dimension: D,
    bytes: u64,
    allocations: u64,
    admit_share: impl FnOnce() -> Result<W, RetainedWriterError<D>>,
) -> Result<RetainedStorageAdmission<O, P, D>, RetainedWriterError<D>>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord + fmt::Debug,
    W: AdmittedShareWork<D>,
{
    let preflight = account
        .try_begin_account_preflight()
        .map_err(RetainedWriterError::AccountPoisoned)?;
    let reservation = storage
        .reserve(phase, dimension, bytes)
        .map_err(RetainedWriterError::Ledger)?;
    let action = preflight
        .admit_action()
        .map_err(map_account_action_admission_error)?;
    let share = match catch_unwind(AssertUnwindSafe(admit_share)) {
        Ok(result) => result?,
        Err(payload) => {
            let poisoned = account.record_poison(AccountPoisonReason::OwnershipGraphUnverified);
            discard_untrusted_panic_payload(payload);
            return Err(RetainedWriterError::AccountPoisoned(poisoned));
        }
    };
    let mut admission = account
        .try_admit_retained_after_action(action, AdmissionCharge::new(bytes, allocations), share)
        .map_err(|cause| match cause {
            RetainedShareAdmissionError::Physical(cause) => RetainedWriterError::Physical(cause),
            RetainedShareAdmissionError::Ledger(cause) => RetainedWriterError::Ledger(cause),
        })?;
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
