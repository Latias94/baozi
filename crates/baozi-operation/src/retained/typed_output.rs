//! Exact source identity and account-bound sharing of actual typed storage.

use super::allocation::RetainedAllocation;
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
        if !account.is_same_account(self.account()) {
            return Err(RetainedWriterError::ForeignAccount);
        }
        let compatible = matches!(lineage, CanonicalLineageAuthority::Fresh)
            || matches!(lineage, CanonicalLineageAuthority::TypedDerived { source_set }
                if source_set == self.set_id);
        if !compatible {
            return Err(RetainedWriterError::OwnershipUnverified);
        }
        Ok(CanonicalLineageAuthority::TypedDerived {
            source_set: self.set_id,
        })
    }

    pub(crate) fn share_storage_with<T, D>(
        &self,
        account: &PhysicalStorageAccount,
        source: &SharedRetainedStorage<T>,
    ) -> Result<SharedRetainedStorage<T>, RetainedWriterError<D>>
    where
        T: Send + Sync + 'static,
    {
        if !self.account.is_same_account(account) || !source.belongs_to(account) {
            return Err(RetainedWriterError::ForeignAccount);
        }
        Ok(SharedRetainedStorage::from_allocation(RetainedAllocation {
            inner: source.allocation().inner.share(),
        }))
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
