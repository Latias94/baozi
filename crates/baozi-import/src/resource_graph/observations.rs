use crate::dependency::{DependencyRequirement, DependencyRoleId};
use crate::metered_storage::AccountedVec;
use crate::store::ImportStoreReservation;
use baozi_io::AssetPath;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Primary,
    Dependency,
}

/// One actual authority-qualified acquisition. Equal labels/bytes do not merge rows.
/// Its identity drops before the retained reservation covering the string backing.
#[derive(Debug)]
pub struct ImportResource {
    pub(super) kind: ResourceKind,
    pub(super) identity: ResourceIdentity,
    pub(super) byte_length: u64,
    pub(super) _identity_storage: ImportStoreReservation,
}

impl ImportResource {
    pub const fn kind(&self) -> ResourceKind {
        self.kind
    }
    pub const fn identity(&self) -> &ResourceIdentity {
        &self.identity
    }
    pub const fn byte_length(&self) -> u64 {
        self.byte_length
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

/// The outcome of a request, borrowing its target or failure evidence from the owner.
#[derive(Debug, Clone, Copy)]
pub enum ResourceRequestOutcome<'r> {
    Available {
        target: &'r ImportResource,
    },
    Unavailable {
        class: ResourceUnavailableClass,
        code: ResourceUnavailableCode,
        identity_evidence: Option<&'r ResourceIdentity>,
    },
}

#[derive(Debug)]
pub(super) enum RequestOutcomeRecord {
    Available {
        target: usize,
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

/// Paths and spelling drop before their retained backing reservations.
#[derive(Debug)]
pub(super) struct RequestRecord {
    pub(super) origin: usize,
    pub(super) role: DependencyRoleId,
    pub(super) requirement: DependencyRequirement,
    pub(super) reference: ResourceReference,
    pub(super) authored_reference: ResourceReferenceDetail,
    pub(super) outcome: RequestOutcomeRecord,
    pub(super) _identity_storage: [Option<ImportStoreReservation>; 2],
}

/// One admitted dependency request, resolved through its actual resource owner.
/// Repeated requests remain separate rows. Returned references borrow the owner,
/// so they remain usable after this temporary view is dropped.
///
/// A request cannot outlive the evidence that owns its records:
///
/// ```compile_fail,E0505
/// fn request_after_drop(evidence: baozi_import::ImportEvidence) {
///     let request = evidence.resources().requests().next().unwrap();
///     drop(evidence);
///     let _ = request.origin();
/// }
/// ```
#[derive(Clone, Copy)]
pub struct ResourceRequest<'r> {
    owner: &'r ImportResources,
    row: &'r RequestRecord,
}

impl<'r> ResourceRequest<'r> {
    pub fn origin(&self) -> &'r ImportResource {
        self.owner.resource(self.row.origin)
    }
    pub fn target(&self) -> Option<&'r ImportResource> {
        match &self.row.outcome {
            RequestOutcomeRecord::Available { target } => Some(self.owner.resource(*target)),
            RequestOutcomeRecord::Unavailable { .. } => None,
        }
    }
    pub const fn role(&self) -> &'r DependencyRoleId {
        &self.row.role
    }
    pub const fn requirement(&self) -> DependencyRequirement {
        self.row.requirement
    }
    pub const fn reference(&self) -> &'r ResourceReference {
        &self.row.reference
    }
    pub const fn authored_reference(&self) -> &'r ResourceReferenceDetail {
        &self.row.authored_reference
    }
    pub fn outcome(&self) -> ResourceRequestOutcome<'r> {
        match &self.row.outcome {
            RequestOutcomeRecord::Available { target } => ResourceRequestOutcome::Available {
                target: self.owner.resource(*target),
            },
            RequestOutcomeRecord::Unavailable {
                class,
                code,
                identity_evidence,
            } => ResourceRequestOutcome::Unavailable {
                class: *class,
                code: *code,
                identity_evidence: identity_evidence.as_ref(),
            },
        }
    }
}

impl std::fmt::Debug for ResourceRequest<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceRequest")
            .field("origin", self.origin())
            .field("role", self.role())
            .field("requirement", &self.requirement())
            .field("reference", self.reference())
            .field("authored_reference", self.authored_reference())
            .field("outcome", &self.outcome())
            .finish()
    }
}

/// Actual session observations with owner-borrowed resource navigation.
#[derive(Debug)]
pub struct ImportResources {
    primary: ImportResource,
    dependencies: Vec<ImportResource>,
    requests: Vec<RequestRecord>,
}

/// The session keeps the source path while parsing and through terminal completion.
#[derive(Debug)]
pub(super) struct PendingPrimary {
    pub(super) byte_length: u64,
    pub(super) identity_storage: ImportStoreReservation,
}

#[derive(Debug)]
pub(crate) struct PendingImportResources {
    primary: PendingPrimary,
    dependencies: AccountedVec<ImportResource>,
    requests: AccountedVec<RequestRecord>,
}

impl PendingImportResources {
    pub(super) fn new(
        primary: PendingPrimary,
        dependencies: AccountedVec<ImportResource>,
        requests: AccountedVec<RequestRecord>,
    ) -> Self {
        Self {
            primary,
            dependencies,
            requests,
        }
    }

    /// Transfers the original session path after successful terminal completion.
    pub(crate) fn into_resources(self, source: AssetPath) -> ImportResources {
        ImportResources {
            primary: ImportResource {
                kind: ResourceKind::Primary,
                identity: ResourceIdentity::new(
                    source,
                    ResourceIdentityStability::SessionOpaque(
                        ResourceSessionOpaqueReason::UnregisteredCallerIdentity,
                    ),
                ),
                byte_length: self.primary.byte_length,
                _identity_storage: self.primary.identity_storage,
            },
            dependencies: self.dependencies.into_vec(),
            requests: self.requests.into_vec(),
        }
    }
}

impl ImportResources {
    pub const fn primary(&self) -> &ImportResource {
        &self.primary
    }

    /// Returns the primary resource followed by dependencies in acquisition order.
    pub fn acquired(
        &self,
    ) -> impl ExactSizeIterator<Item = &ImportResource>
    + DoubleEndedIterator
    + std::iter::FusedIterator
    + Clone
    + '_ {
        (0..1 + self.dependencies.len()).map(move |index| self.resource(index))
    }

    pub fn requests(
        &self,
    ) -> impl ExactSizeIterator<Item = ResourceRequest<'_>>
    + DoubleEndedIterator
    + std::iter::FusedIterator
    + Clone
    + '_ {
        self.requests
            .iter()
            .map(move |row| ResourceRequest { owner: self, row })
    }

    fn resource(&self, index: usize) -> &ImportResource {
        if index == 0 {
            &self.primary
        } else {
            &self.dependencies[index - 1]
        }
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
