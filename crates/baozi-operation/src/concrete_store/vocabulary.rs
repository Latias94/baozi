//! Runtime brands and the original vocabulary retained by owned diagnostics.

use crate::retained::RetainedHandleSharePlan;
use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_STORE_KEY_DOMAIN_ID: AtomicU64 = AtomicU64::new(1);

/// Stable identity of one Baozi-managed concrete-store semantic catalog.
///
/// The fixed namespace and nonzero revision are registry data, never process-local allocation
/// order. A registry must assign namespaces canonically and increment the revision whenever a local
/// identifier changes meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreSemanticCatalogId {
    namespace: [u8; 16],
    revision: NonZeroU32,
}

impl StoreSemanticCatalogId {
    /// Declares one registry-normalized catalog identity.
    ///
    /// This inert value grants no host admission, registry authority, or BaoziVerified status.
    /// Those claims require an independent host-owned registry and evidence decision.
    pub const fn new(namespace: [u8; 16], revision: NonZeroU32) -> Self {
        Self {
            namespace,
            revision,
        }
    }

    /// Returns the fixed registry namespace.
    pub const fn namespace(self) -> [u8; 16] {
        self.namespace
    }

    /// Returns the semantic-catalog revision.
    pub const fn revision(self) -> NonZeroU32 {
        self.revision
    }

    /// Returns the canonical namespace-plus-revision encoding.
    pub const fn to_canonical_bytes(self) -> [u8; 20] {
        let revision = self.revision.get().to_be_bytes();
        let mut encoded = [0_u8; 20];
        let mut index = 0;
        while index < self.namespace.len() {
            encoded[index] = self.namespace[index];
            index += 1;
        }
        encoded[16] = revision[0];
        encoded[17] = revision[1];
        encoded[18] = revision[2];
        encoded[19] = revision[3];
        encoded
    }
}

/// Stable, host-normalized semantic identity for one accounting phase.
///
/// This inert value contains no process-local brand, pointer, callback, plugin state, or allocation
/// order and is suitable for stable diagnostic identities.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StorePhaseSemanticId(StoreSemanticIdentity);

impl StorePhaseSemanticId {
    /// Declares one stable phase semantic identity.
    ///
    /// Construction alone grants no runtime admission, registry authority, or verification claim.
    pub const fn new(catalog: StoreSemanticCatalogId, local: NonZeroU64) -> Self {
        Self(StoreSemanticIdentity { catalog, local })
    }

    /// Returns the owning semantic-catalog identity.
    pub const fn catalog(self) -> StoreSemanticCatalogId {
        self.0.catalog
    }

    /// Returns the catalog-local stable identifier.
    pub const fn local(self) -> NonZeroU64 {
        self.0.local
    }

    /// Returns the canonical kind-plus-catalog-plus-local encoding.
    pub const fn to_canonical_bytes(self) -> [u8; 29] {
        self.0.to_canonical_bytes(1)
    }
}

/// Stable, host-normalized semantic identity for one accounting dimension.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreDimensionSemanticId(StoreSemanticIdentity);

impl StoreDimensionSemanticId {
    /// Declares one stable dimension semantic identity.
    ///
    /// Construction alone grants no runtime admission, registry authority, or verification claim.
    pub const fn new(catalog: StoreSemanticCatalogId, local: NonZeroU64) -> Self {
        Self(StoreSemanticIdentity { catalog, local })
    }

    /// Returns the owning semantic-catalog identity.
    pub const fn catalog(self) -> StoreSemanticCatalogId {
        self.0.catalog
    }

    /// Returns the catalog-local stable identifier.
    pub const fn local(self) -> NonZeroU64 {
        self.0.local
    }

    /// Returns the canonical kind-plus-catalog-plus-local encoding.
    pub const fn to_canonical_bytes(self) -> [u8; 29] {
        self.0.to_canonical_bytes(2)
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct StoreSemanticIdentity {
    catalog: StoreSemanticCatalogId,
    local: NonZeroU64,
}

impl StoreSemanticIdentity {
    const fn to_canonical_bytes(self, kind: u8) -> [u8; 29] {
        let catalog = self.catalog.to_canonical_bytes();
        let local = self.local.get().to_be_bytes();
        let mut encoded = [0_u8; 29];
        encoded[0] = kind;
        let mut index = 0;
        while index < catalog.len() {
            encoded[index + 1] = catalog[index];
            index += 1;
        }
        index = 0;
        while index < local.len() {
            encoded[index + 21] = local[index];
            index += 1;
        }
        encoded
    }
}

/// Process-local authority for one normalized concrete-store key vocabulary.
///
/// A domain is only a runtime brand, host-admission authority, and linear lifetime anchor; it is not
/// stable wire data, digest input, user-visible semantics, or a semantic-to-ordinal mapping. The
/// original domain resolves the keys retained by diagnostics. The direct owner moves that domain
/// into its result without another mapping allocation or reference count. Plugins receive only
/// host-admitted keys and never this authority.
///
/// The authority is intentionally neither `Clone` nor `Copy`:
///
/// ```compile_fail,E0277
/// use baozi_operation::StoreKeyDomain;
///
/// fn require_copy<T: Copy>() {}
/// require_copy::<StoreKeyDomain>();
/// ```
pub struct StoreKeyDomain {
    id: NonZeroU64,
    catalog: StoreSemanticCatalogId,
}

impl StoreKeyDomain {
    /// Issues one unique process-local key authority.
    pub fn try_new(catalog: StoreSemanticCatalogId) -> Result<Self, StoreKeyDomainCreateError> {
        let id = NEXT_STORE_KEY_DOMAIN_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                (next != 0).then(|| next.wrapping_add(1))
            })
            .map_err(|_| StoreKeyDomainCreateError::Exhausted)?;
        let id = NonZeroU64::new(id).ok_or(StoreKeyDomainCreateError::Exhausted)?;
        Ok(Self { id, catalog })
    }

    /// Returns this authority's frozen semantic-catalog identity.
    pub const fn catalog(&self) -> StoreSemanticCatalogId {
        self.catalog
    }

    /// Uses host authority to admit one phase identity into this runtime domain.
    ///
    /// A matching catalog is necessary but does not by itself imply registry ownership or
    /// BaoziVerified evidence status; this call is the host's explicit runtime-admission decision.
    pub fn try_admit_phase(&self, semantic: StorePhaseSemanticId) -> Option<StorePhaseKey> {
        if semantic.catalog() == self.catalog {
            Some(StorePhaseKey {
                brand: self.id,
                local: semantic.local(),
            })
        } else {
            None
        }
    }

    /// Uses host authority to admit one dimension identity into this runtime domain.
    ///
    /// A matching catalog is necessary but does not by itself imply registry ownership or
    /// BaoziVerified evidence status; this call is the host's explicit runtime-admission decision.
    pub fn try_admit_dimension(
        &self,
        semantic: StoreDimensionSemanticId,
    ) -> Option<StoreDimensionKey> {
        if semantic.catalog() == self.catalog {
            Some(StoreDimensionKey {
                brand: self.id,
                local: semantic.local(),
            })
        } else {
            None
        }
    }

    /// Resolves a phase admitted by this original domain into its stable semantic identity.
    /// A foreign runtime key cannot be interpreted with this domain's catalog.
    pub fn resolve_phase(&self, key: StorePhaseKey) -> Option<StorePhaseSemanticId> {
        self.owns_phase(key)
            .then(|| StorePhaseSemanticId::new(self.catalog, key.local))
    }

    /// Resolves a dimension admitted by this original domain into its stable semantic identity.
    /// Membership in a ledger is checked separately from domain ownership.
    pub fn resolve_dimension(&self, key: StoreDimensionKey) -> Option<StoreDimensionSemanticId> {
        self.owns_dimension(key)
            .then(|| StoreDimensionSemanticId::new(self.catalog, key.local))
    }

    pub(super) fn owns_phase(&self, key: StorePhaseKey) -> bool {
        key.brand == self.id
    }

    pub(super) fn owns_dimension(&self, key: StoreDimensionKey) -> bool {
        key.brand == self.id
    }
}

impl fmt::Debug for StoreKeyDomain {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoreKeyDomain")
            .finish_non_exhaustive()
    }
}

/// Failure while issuing a process-local concrete-store key authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreKeyDomainCreateError {
    Exhausted,
}

impl fmt::Display for StoreKeyDomainCreateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exhausted => formatter.write_str("concrete-store key domain space is exhausted"),
        }
    }
}

impl std::error::Error for StoreKeyDomainCreateError {}

/// Inert runtime phase identity admitted by one original key domain.
/// Stable meaning is resolved through that domain or its retained terminal evidence.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StorePhaseKey {
    brand: NonZeroU64,
    local: NonZeroU64,
}

impl fmt::Debug for StorePhaseKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StorePhaseKey")
            .field("local", &self.local)
            .finish_non_exhaustive()
    }
}

/// Inert runtime dimension identity admitted by one original key domain.
/// Hashing and ordering identify runtime keys; stable serialization uses resolved semantics.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreDimensionKey {
    brand: NonZeroU64,
    local: NonZeroU64,
}

impl fmt::Debug for StoreDimensionKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoreDimensionKey")
            .field("local", &self.local)
            .finish_non_exhaustive()
    }
}

/// Real work roles for sharing a retained account or typed allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainedStoreSharePlan<D = StoreDimensionKey> {
    clone_dimension: D,
    retained_handle_dimension: D,
}

impl<D: Copy + PartialEq> RetainedStoreSharePlan<D> {
    /// Selects the original ledger dimensions charged by actual handle sharing.
    pub const fn new(clone_dimension: D, retained_handle_dimension: D) -> Self {
        Self {
            clone_dimension,
            retained_handle_dimension,
        }
    }

    pub(super) const fn into_raw(self) -> RetainedHandleSharePlan<D> {
        RetainedHandleSharePlan::new(self.clone_dimension, self.retained_handle_dimension)
    }
}
