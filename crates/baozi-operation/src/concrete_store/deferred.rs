//! Deferred completion of the original unattached numeric invocation.

use super::*;

/// Original account admission and domain retained until body cleanup has completed.
pub struct DeferredUnattachedStore<'account> {
    binding: crate::retained::DeferredUnattachedBinding<'account>,
    domain: StoreDomainStamp,
}

impl<'inv, 'account, O, PP, U, L> BoundStoreOperation<'inv, 'account, O, PP, U, L>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub fn defer_unattached(
        self,
        requested: Option<u32>,
    ) -> Result<DeferredUnattachedStore<'account>, StoreRuntimeError> {
        let Self {
            raw,
            domain,
            fallback,
            lineage,
        } = self;
        drop((fallback, lineage));
        let binding = raw
            .defer_unattached(requested.map(PreparationFailureCode::domain))
            .map_err(|_| StoreRuntimeError::OwnershipUnverified)?;
        Ok(DeferredUnattachedStore {
            binding,
            domain: domain.defer(),
        })
    }
}

impl<O, PP, U> StoreInvocationRoot<O, PP, U>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub fn prepare_deferred_unattached(
        &mut self,
        pending: DeferredUnattachedStore<'_>,
        final_progress: FinalProgress<PP, U>,
    ) -> Result<StoreLedgerEvidence, StoreRuntimeError> {
        let DeferredUnattachedStore { binding, domain } = pending;
        let domain = StoreDomainLoan::resume(&mut self.domain, domain)
            .ok_or(StoreRuntimeError::OwnershipUnverified)?;
        let prepared = self
            .raw
            .prepare_unattached_terminal(binding, final_progress)
            .map_err(|_| StoreRuntimeError::OwnershipUnverified)?;
        let cause = prepared.cause.map_or(StoreTerminalCause::Success, |cause| {
            StoreTerminalCause::Failure(StorePreparationFailure::from_raw(cause))
        });
        Ok(StoreLedgerEvidence::from_unattached_snapshot(
            prepared.snapshot,
            cause,
            domain.into_owned(),
            prepared.contained,
        ))
    }
}
