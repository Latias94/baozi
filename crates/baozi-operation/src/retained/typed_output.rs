//! Exact source identity and account-bound sharing of actual typed storage.

use super::*;

/// Inline account and exact publication identity carried by the domain's immutable output.
/// It contains no payload table, count directory, or owner registry.
pub struct StoreOutputLineage {
    account: PhysicalStorageAccount,
    set_id: RetainedSetId,
}

impl StoreOutputLineage {
    pub fn account(&self) -> &PhysicalStorageAccount {
        &self.account
    }

    pub fn is_same_publication(&self, other: &Self) -> bool {
        self.set_id == other.set_id && self.account.is_same_account(&other.account)
    }

    pub(in crate::retained) fn bind_source<D>(
        &self,
        account: &PhysicalStorageAccount,
        lineage: CanonicalLineageAuthority,
    ) -> Result<CanonicalLineageAuthority, RetainedWriterError<D>> {
        let preflight = account
            .try_begin_account_preflight()
            .map_err(RetainedWriterError::AccountPoisoned)?;
        if !account.is_same_account(self.account()) {
            return Err(RetainedWriterError::ForeignAccount);
        }
        let compatible = matches!(lineage, CanonicalLineageAuthority::Fresh)
            || matches!(lineage, CanonicalLineageAuthority::TypedDerived { source_set }
                if source_set == self.set_id);
        if !compatible {
            return Err(RetainedWriterError::OwnershipUnverified);
        }
        drop(preflight);
        Ok(CanonicalLineageAuthority::TypedDerived {
            source_set: self.set_id,
        })
    }

    #[allow(
        clippy::result_large_err,
        reason = "the sharing callback preserves the actual retained owner on failed completion"
    )]
    pub(crate) fn share_storage_with<T, D, W>(
        &self,
        account: &PhysicalStorageAccount,
        source: &SharedRetainedStorage<T>,
        admit: impl FnOnce() -> Result<W, RetainedWriterError<D>>,
    ) -> Result<SharedRetainedStorage<T>, RetainedWriterError<D>>
    where
        T: Send + Sync + 'static,
        W: AdmittedShareWork<D>,
    {
        let preflight = account
            .try_begin_account_preflight()
            .map_err(RetainedWriterError::AccountPoisoned)?;
        if !self.account.is_same_account(account) || !source.belongs_to(account) {
            return Err(RetainedWriterError::ForeignAccount);
        }
        let action = preflight
            .admit_action()
            .map_err(map_account_action_admission_error)?;
        let admitted = admit()?;
        action
            .run(|_| admitted.try_share_storage(source))
            .map_err(|failure| {
                let (allocation, cause) = failure.into_parts();
                drop(allocation);
                RetainedWriterError::Ledger(cause)
            })
    }

    pub(super) fn from_committed(account: PhysicalStorageAccount, set_id: RetainedSetId) -> Self {
        Self { account, set_id }
    }
}

impl fmt::Debug for StoreOutputLineage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoreOutputLineage").finish_non_exhaustive()
    }
}
