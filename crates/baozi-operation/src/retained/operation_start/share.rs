use super::config::{
    RetainedHandleSharePlan, RetainedWriterError, map_account_action_admission_error,
};
use crate::ledger::InternalWork;
use crate::retained::allocation::RetainedAllocation;
use crate::retained::physical::PhysicalStorageAccount;
use std::fmt;

mod borrowed;
use borrowed::admit_internal_share_before_physical;

pub(crate) struct RetainedShareWorkCompletionFailure<T, D> {
    owner: T,
    cause: crate::ledger::LedgerCause<D>,
}

impl<T, D> RetainedShareWorkCompletionFailure<T, D> {
    pub(crate) fn into_parts(self) -> (T, crate::ledger::LedgerCause<D>) {
        (self.owner, self.cause)
    }
}

/// Static completion adapter for the single physical clone/typed-handle implementation.
/// Each caller lends its existing numeric frame through the admitted borrowed work.
pub(crate) trait AdmittedShareWork<D>: Sized {
    #[allow(
        clippy::result_large_err,
        reason = "failed completion owns the actual shared storage until its cleanup is resolved"
    )]
    fn try_share_storage<T>(
        self,
        source: &crate::retained::SharedRetainedStorage<T>,
    ) -> Result<
        crate::retained::SharedRetainedStorage<T>,
        RetainedShareWorkCompletionFailure<crate::retained::SharedRetainedStorage<T>, D>,
    > {
        share_allocation_after_admitted_work(self, source.allocation())
            .map(crate::retained::SharedRetainedStorage::from_allocation)
            .map_err(|failure| {
                let (owner, cause) = failure.into_parts();
                RetainedShareWorkCompletionFailure {
                    owner: crate::retained::SharedRetainedStorage::from_allocation(owner),
                    cause,
                }
            })
    }

    fn complete_reference_clone(&mut self) -> Result<(), crate::ledger::LedgerCause<D>>;
    fn complete_typed_handle(self) -> Result<(), crate::ledger::LedgerCause<D>>;
    fn finish_partial(self) -> Result<(), crate::ledger::LedgerCause<D>>;

    fn try_share_account(
        mut self,
        account: &PhysicalStorageAccount,
    ) -> Result<PhysicalStorageAccount, RetainedShareWorkCompletionFailure<PhysicalStorageAccount, D>>
    {
        let inner = account.inner.share();
        if let Err(cause) = self.complete_reference_clone() {
            let cause = self.finish_partial().err().unwrap_or(cause);
            return Err(RetainedShareWorkCompletionFailure {
                owner: PhysicalStorageAccount { inner },
                cause,
            });
        }
        let owner = PhysicalStorageAccount { inner };
        if let Err(cause) = self.complete_typed_handle() {
            return Err(RetainedShareWorkCompletionFailure { owner, cause });
        }
        Ok(owner)
    }
}

/// Allocation handles remain private to retained storage, independently of the numeric adapter.
fn share_allocation_after_admitted_work<T, D>(
    mut work: impl AdmittedShareWork<D>,
    allocation: &RetainedAllocation<T>,
) -> Result<RetainedAllocation<T>, RetainedShareWorkCompletionFailure<RetainedAllocation<T>, D>> {
    let inner = allocation.inner.share();
    if let Err(cause) = work.complete_reference_clone() {
        let cause = work.finish_partial().err().unwrap_or(cause);
        return Err(RetainedShareWorkCompletionFailure {
            owner: RetainedAllocation { inner },
            cause,
        });
    }
    let owner = RetainedAllocation { inner };
    if let Err(cause) = work.complete_typed_handle() {
        return Err(RetainedShareWorkCompletionFailure { owner, cause });
    }
    Ok(owner)
}

pub(in crate::retained) fn try_share_account<D: Copy + Ord + fmt::Debug>(
    work: &mut InternalWork<'_, D>,
    account: &PhysicalStorageAccount,
    plan: RetainedHandleSharePlan<D>,
) -> Result<PhysicalStorageAccount, RetainedWriterError<D>> {
    let action = account
        .try_admit_account_action()
        .map_err(map_account_action_admission_error)?;
    let admitted = admit_internal_share_before_physical(work, account, plan)?;
    action
        .run(|account| admitted.try_share_account(account))
        .map_err(|failure| RetainedWriterError::Ledger(failure.into_parts().1))
}
