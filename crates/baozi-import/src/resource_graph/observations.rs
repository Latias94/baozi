use crate::dependency::{DependencyRequirement, DependencyRoleId};
use crate::metered_storage::AccountedVec;
use crate::store::ImportStoreReservation;
use baozi_io::AssetPath;

/// SHA-256 of the complete immutable acquired snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SnapshotDigest([u8; 32]);

impl SnapshotDigest {
    pub const fn as_bytes(self) -> [u8; 32] {
        self.0
    }
    pub(crate) const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
    #[cfg(test)]
    pub(super) fn of(bytes: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        Self(Sha256::digest(bytes).into())
    }
}

/// An index into one report's resource observations, unrelated to Scene/source IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResourceRecordId(pub(super) usize);

impl ResourceRecordId {
    pub const fn index(self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Primary,
    Dependency,
}

/// One actual authority-qualified acquisition. Equal labels/bytes do not merge rows.
/// Its identity drops before the retained reservation covering the string backing.
#[derive(Debug)]
pub struct ImportResource {
    pub(super) id: ResourceRecordId,
    pub(super) kind: ResourceKind,
    pub(super) identity: ResourceIdentity,
    pub(super) byte_length: u64,
    pub(super) content_digest: SnapshotDigest,
    pub(super) _identity_storage: ImportStoreReservation,
}

impl ImportResource {
    pub const fn id(&self) -> ResourceRecordId {
        self.id
    }
    pub const fn kind(&self) -> ResourceKind {
        self.kind
    }
    pub const fn identity(&self) -> &ResourceIdentity {
        &self.identity
    }
    pub const fn byte_length(&self) -> u64 {
        self.byte_length
    }
    pub const fn content_digest(&self) -> SnapshotDigest {
        self.content_digest
    }
}

/// Safe logical reference, distinct from any redirected authorized target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceReference {
    Normalized(ResourceIdentity),
    Rejected {
        class: ResourceUnavailableClass,
        code: ResourceUnavailableCode,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceRequestOutcome {
    Available {
        target: ResourceRecordId,
    },
    Unavailable {
        class: ResourceUnavailableClass,
        code: ResourceUnavailableCode,
        identity_evidence: Option<ResourceIdentity>,
    },
}

/// Safe admitted authored spelling, or redaction with the original UTF-8 byte length.
#[derive(Debug)]
pub struct ResourceReferenceDetail {
    pub(super) spelling: Option<String>,
    pub(super) byte_length: usize,
    pub(super) truncated: bool,
    pub(super) _storage: Option<ImportStoreReservation>,
}
impl ResourceReferenceDetail {
    pub fn spelling(&self) -> Option<&str> {
        self.spelling.as_deref()
    }
    pub const fn redacted(&self) -> bool {
        self.spelling.is_none()
    }
    pub const fn byte_length(&self) -> usize {
        self.byte_length
    }
    pub const fn truncated(&self) -> bool {
        self.truncated
    }
}

/// One admitted dependency request; repeated requests remain separate rows.
/// Paths and spelling drop before their retained backing reservations.
#[derive(Debug)]
pub struct ResourceRequest {
    pub(super) origin: ResourceRecordId,
    pub(super) role: DependencyRoleId,
    pub(super) requirement: DependencyRequirement,
    pub(super) reference: ResourceReference,
    pub(super) authored_reference: ResourceReferenceDetail,
    pub(super) outcome: ResourceRequestOutcome,
    pub(super) _identity_storage: [Option<ImportStoreReservation>; 2],
}
impl ResourceRequest {
    pub const fn origin(&self) -> ResourceRecordId {
        self.origin
    }
    pub const fn role(&self) -> &DependencyRoleId {
        &self.role
    }
    pub const fn requirement(&self) -> DependencyRequirement {
        self.requirement
    }
    pub const fn reference(&self) -> &ResourceReference {
        &self.reference
    }
    pub const fn authored_reference(&self) -> &ResourceReferenceDetail {
        &self.authored_reference
    }
    pub const fn outcome(&self) -> &ResourceRequestOutcome {
        &self.outcome
    }
}

/// Actual session observations; ordering and IDs have report-local meaning only.
#[derive(Debug)]
pub struct ImportResources {
    pub(super) primary: ResourceRecordId,
    pub(super) acquired: AccountedVec<ImportResource>,
    pub(super) requests: AccountedVec<ResourceRequest>,
}
impl ImportResources {
    pub const fn primary(&self) -> ResourceRecordId {
        self.primary
    }
    pub fn acquired(&self) -> &[ImportResource] {
        &self.acquired
    }
    pub fn requests(&self) -> &[ResourceRequest] {
        &self.requests
    }
    pub fn resource(&self, id: ResourceRecordId) -> Option<&ImportResource> {
        self.acquired.get(id.0)
    }
}
/// Why a resource identity cannot claim cross-session stability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ResourceSessionOpaqueReason {
    UnregisteredCallerIdentity,
    UnregisteredResolverIdentity,
}

/// Identity stability carried with one resource identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ResourceIdentityStability {
    Stable {
        owner: &'static str,
        schema: &'static str,
        version: u64,
    },
    SessionOpaque(ResourceSessionOpaqueReason),
}

/// A sanitized public resource identity and its separate identity stability.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResourceIdentity {
    value: AssetPath,
    stability: ResourceIdentityStability,
}

impl ResourceIdentity {
    pub(super) fn new(value: AssetPath, stability: ResourceIdentityStability) -> Self {
        Self { value, stability }
    }

    pub const fn value(&self) -> &AssetPath {
        &self.value
    }

    pub const fn stability(&self) -> &ResourceIdentityStability {
        &self.stability
    }
}

/// Stable public class for an unavailable logical relation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ResourceUnavailableClass {
    Reference,
    Policy,
    Io,
    Resource,
    Control,
    TrustedExtension,
    Contract,
}

/// Stable public code for an unavailable logical relation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceUnavailableCode(&'static str);

impl ResourceUnavailableCode {
    pub const fn as_str(self) -> &'static str {
        self.0
    }

    pub(super) const fn new(value: &'static str) -> Self {
        Self(value)
    }
}
