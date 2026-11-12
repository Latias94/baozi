//! Internal retained shares borrow the numeric owner only through the physical clone and handle.

use super::*;
use crate::control::discard_untrusted_panic_payload;
use crate::ledger::{ExclusiveWork, InternalWork, WorkFrame, WorkLane};
use crate::retained::AccountPoisonReason;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub(in crate::retained) fn admit_internal_share<'op, D: Copy + fmt::Debug>(
    work: &'op mut InternalWork<'_, D>,
    plan: RetainedHandleSharePlan,
) -> Result<BorrowedRetainedShareWork<'op, D>, RetainedWriterError<D>> {
    admit_internal_share_charges(work, plan.charges())
}

fn admit_internal_share_charges<'op, D: Copy + fmt::Debug>(
    work: &'op mut InternalWork<'_, D>,
    charges: [(usize, u64); 2],
) -> Result<BorrowedRetainedShareWork<'op, D>, RetainedWriterError<D>> {
    let mut work = work.reborrow().map_err(RetainedWriterError::Ledger)?;
    let amounts = charges.map(|(_, amount)| amount);
    let frame = work
        .work
        .admit_observed(
            charges.map(|(position, _)| position),
            amounts,
            WorkLane::Internal,
        )
        .map_err(RetainedWriterError::Ledger)?;
    Ok(BorrowedRetainedShareWork {
        work,
        frame,
        amounts,
    })
}

pub(in crate::retained) fn admit_internal_share_before_physical<'op, D: Copy + fmt::Debug>(
    work: &'op mut InternalWork<'_, D>,
    account: &PhysicalStorageAccount,
    plan: RetainedHandleSharePlan,
) -> Result<BorrowedRetainedShareWork<'op, D>, RetainedWriterError<D>> {
    match catch_unwind(AssertUnwindSafe(move || {
        let work = work;
        admit_internal_share(work, plan)
    })) {
        Ok(result) => result,
        Err(payload) => {
            let poisoned = account.record_poison(AccountPoisonReason::OwnershipGraphUnverified);
            discard_untrusted_panic_payload(payload);
            Err(RetainedWriterError::AccountPoisoned(poisoned))
        }
    }
}

pub(in crate::retained) struct BorrowedRetainedShareWork<'op, D: Copy> {
    work: ExclusiveWork<'op, D>,
    frame: WorkFrame<2>,
    amounts: [u64; 2],
}

impl<D: Copy> BorrowedRetainedShareWork<'_, D> {
    fn complete(&mut self, amounts: [u64; 2]) -> Result<(), crate::ledger::LedgerCause<D>> {
        self.frame
            .complete_batch_with_outcome(&mut self.work.work, amounts)
            .into_result()
    }

    fn resolve(&mut self, abandoned: bool) -> Result<(), crate::ledger::LedgerCause<D>> {
        self.frame.resolve(&mut self.work.work, abandoned)
    }
}

impl<D: Copy> AdmittedShareWork<D> for BorrowedRetainedShareWork<'_, D> {
    fn complete_reference_clone(&mut self) -> Result<(), crate::ledger::LedgerCause<D>> {
        self.complete([self.amounts[0], 0])
    }

    fn complete_typed_handle(mut self) -> Result<(), crate::ledger::LedgerCause<D>> {
        if let Err(cause) = self.complete([0, self.amounts[1]]) {
            self.resolve(false)?;
            return Err(cause);
        }
        self.resolve(false)
    }

    fn finish_partial(mut self) -> Result<(), crate::ledger::LedgerCause<D>> {
        self.resolve(false)
    }
}

impl<D: Copy> Drop for BorrowedRetainedShareWork<'_, D> {
    fn drop(&mut self) {
        if self.frame.active {
            let _ = self.resolve(true);
        }
    }
}

#[cfg(test)]
mod tests;
