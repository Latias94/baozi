use crate::asset_open::AssetSnapshot;
use crate::diagnostic::DiagnosticSource;
use crate::error::{CauseOwner, ScopeAbortCause};
use crate::ledger::ImportDimension;
use crate::store::{ImportRootExecution, ImportStoreReservation};
use baozi_io::__semantic_identity::{
    RegisteredAssetResolution, RegisteredResolverProfile, StableResourceIdentitySchema,
};
use baozi_io::{AssetIo, AssetOpenErrorKind, AssetPath, AssetReadErrorKind, AuthorityDomain};
use baozi_operation::{CapacityPlan, CapacityPlanError, LedgerCause, ReplacementCapacityPlan};
use std::collections::hash_map::RandomState;
#[cfg(test)]
use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub const MAX_DEPENDENCY_ROLE_ID_BYTES: usize = 64;

/// A stable descriptor-owned dependency role identifier.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DependencyRoleId([u8; MAX_DEPENDENCY_ROLE_ID_BYTES]);

impl DependencyRoleId {
    pub fn new(value: &str) -> Result<Self, DependencyRoleIdError> {
        Self::from_value(value)
    }

    /// Constructs a literal role with the same grammar as runtime-owned declarations.
    pub const fn from_static(value: &'static str) -> Self {
        match Self::from_value(value) {
            Ok(role) => role,
            Err(_) => panic!("invalid static dependency role"),
        }
    }

    const fn from_value(value: &str) -> Result<Self, DependencyRoleIdError> {
        if let Err(cause) = validate_role_id(value) {
            return Err(cause);
        }
        let mut bytes = [0; MAX_DEPENDENCY_ROLE_ID_BYTES];
        let source = value.as_bytes();
        let mut index = 0;
        while index < source.len() {
            bytes[index] = source[index];
            index += 1;
        }
        Ok(Self(bytes))
    }

    pub const fn as_str(&self) -> &str {
        let mut len = 0;
        while len < self.0.len() && self.0[len] != 0 {
            len += 1;
        }
        match std::str::from_utf8(self.0.split_at(len).0) {
            Ok(value) => value,
            Err(_) => panic!("DependencyRoleId construction accepts only ASCII bytes"),
        }
    }
}

impl fmt::Debug for DependencyRoleId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("DependencyRoleId")
            .field(&self.as_str())
            .finish()
    }
}

impl fmt::Display for DependencyRoleId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyRoleIdError {
    Empty,
    TooLong,
    InvalidGrammar,
}

impl fmt::Display for DependencyRoleIdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("dependency role id is empty"),
            Self::TooLong => formatter.write_str("dependency role id exceeds its hard limit"),
            Self::InvalidGrammar => formatter
                .write_str("dependency role id must be lowercase ASCII segments separated by dots"),
        }
    }
}

impl Error for DependencyRoleIdError {}

const fn validate_role_id(value: &str) -> Result<(), DependencyRoleIdError> {
    if value.is_empty() {
        return Err(DependencyRoleIdError::Empty);
    }
    if value.len() > MAX_DEPENDENCY_ROLE_ID_BYTES {
        return Err(DependencyRoleIdError::TooLong);
    }
    let bytes = value.as_bytes();
    let mut index = 0;
    let mut segment_started = false;
    let mut previous_hyphen = false;
    while index < bytes.len() {
        match bytes[index] {
            b'a'..=b'z' | b'0'..=b'9' => {
                segment_started = true;
                previous_hyphen = false;
            }
            b'-' if segment_started => previous_hyphen = true,
            b'.' if segment_started && !previous_hyphen => {
                segment_started = false;
            }
            _ => return Err(DependencyRoleIdError::InvalidGrammar),
        }
        index += 1;
    }
    if !segment_started || previous_hyphen {
        return Err(DependencyRoleIdError::InvalidGrammar);
    }
    Ok(())
}

/// Requiredness is frozen by the selected format descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DependencyRequirement {
    Required,
    Optional,
}

/// A bounded logical reference retaining its caller-visible spelling and its
/// canonical path. Policy evaluates this value before cache lookup.
#[derive(Debug, Clone, Copy)]
pub struct DependencyReference<'a> {
    raw: &'a str,
    normalized: &'a AssetPath,
}

impl<'a> DependencyReference<'a> {
    pub(crate) const fn new(raw: &'a str, normalized: &'a AssetPath) -> Self {
        Self { raw, normalized }
    }

    pub const fn raw(&self) -> &'a str {
        self.raw
    }

    pub const fn normalized(&self) -> &'a AssetPath {
        self.normalized
    }
}

/// A normalized resource identity qualified by the backend authority namespace.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct DependencyIdentity {
    authority: AuthorityDomain,
    path: AssetPath,
}

impl DependencyIdentity {
    pub(crate) fn new(authority: AuthorityDomain, path: AssetPath) -> Self {
        Self { authority, path }
    }

    pub fn path(&self) -> &AssetPath {
        &self.path
    }

    /// Returns the backend namespace that qualifies this logical path.
    pub fn authority(&self) -> &AuthorityDomain {
        &self.authority
    }

    pub(crate) fn try_clone(&self) -> Result<Self, DependencyPolicyError> {
        Ok(Self {
            authority: self.authority.clone(),
            path: self
                .path
                .try_clone()
                .map_err(|_| DependencyPolicyError::AllocationFailed)?,
        })
    }
}

/// The declaring source of a dependency failure.
///
/// Asset sources retain their backend namespace. A borrowed source path is a caller label
/// without a backend or persistent byte identity.
#[derive(Debug)]
pub enum DependencySourceIdentity {
    Asset(DependencyIdentity),
    Borrowed { path: AssetPath },
}

impl DependencySourceIdentity {
    pub fn path(&self) -> &AssetPath {
        match self {
            Self::Asset(identity) => identity.path(),
            Self::Borrowed { path } => path,
        }
    }

    /// Returns the actual backend namespace when the declaring source is an asset.
    pub fn authority(&self) -> Option<&AuthorityDomain> {
        match self {
            Self::Asset(identity) => Some(identity.authority()),
            Self::Borrowed { .. } => None,
        }
    }
}

/// Owned context for one failed required dependency request.
///
/// Asset origins and target identities retain their backend namespaces; borrowed origins retain
/// only the caller's source label. The normalized path is the logical reference before resolver
/// redirection; `target_identity` is the authorized open target.
/// Rejected references retain their full byte length without retaining unsafe authored text. Reading this value never allocates or performs IO.
#[derive(Debug)]
pub struct DependencyFailureContext {
    details: Vec<DependencyFailureDetails>,
}

#[derive(Debug)]
struct DependencyFailureDetails {
    origin: DependencySourceIdentity,
    role: DependencyRoleId,
    requested_reference: Option<String>,
    requested_reference_bytes: usize,
    normalized_path: Option<AssetPath>,
    target_identity: Option<DependencyIdentity>,
    cause: ScopeAbortCause,
}

impl DependencyFailureContext {
    const fn details(&self) -> &DependencyFailureDetails {
        &self.details.as_slice()[0]
    }

    /// The resource that declared the failing reference, rather than the primary import source.
    pub fn origin(&self) -> &DependencySourceIdentity {
        &self.details().origin
    }

    pub fn role(&self) -> &DependencyRoleId {
        &self.details().role
    }

    /// Admitted reference spelling, bounded to a complete UTF-8 prefix; rejected text is redacted.
    pub fn requested_reference(&self) -> Option<&str> {
        self.details().requested_reference.as_deref()
    }

    pub fn requested_reference_is_redacted(&self) -> bool {
        self.details().requested_reference.is_none()
    }

    pub const fn requested_reference_bytes(&self) -> usize {
        self.details().requested_reference_bytes
    }

    pub fn requested_reference_is_truncated(&self) -> bool {
        self.requested_reference()
            .is_some_and(|reference| reference.len() != self.requested_reference_bytes())
    }

    /// The normalized logical reference, absent when normalization failed.
    pub fn normalized_path(&self) -> Option<&AssetPath> {
        self.details().normalized_path.as_ref()
    }

    /// The resolver-authorized resource, absent when authorization failed.
    pub fn target_identity(&self) -> Option<&DependencyIdentity> {
        self.details().target_identity.as_ref()
    }

    pub(crate) const fn cause(&self) -> &ScopeAbortCause {
        &self.details().cause
    }

    pub(crate) fn attach_cause(&mut self, cause: ScopeAbortCause) {
        self.details[0].cause = cause;
    }

    pub(crate) fn try_capture(
        exec: &mut ImportRootExecution<'_, '_>,
        origin_authority: Option<&AuthorityDomain>,
        origin_path: &AssetPath,
        role: &DependencyRoleId,
        requested_reference: &str,
        normalized_path: Option<&AssetPath>,
        target_identity: Option<&DependencyIdentity>,
    ) -> Result<(Self, ImportStoreReservation), ScopeAbortCause> {
        const RESOURCE: &str = "required-dependency-failure-context";
        let capacity_error = |cause| ScopeAbortCause::CapacityEnvelope {
            resource: RESOURCE,
            cause,
        };
        let allocation_error = || ScopeAbortCause::Allocation { resource: RESOURCE };
        let mut end = requested_reference.len().min(AssetPath::MAX_BYTES);
        while !requested_reference.is_char_boundary(end) {
            end -= 1;
        }
        let requested_prefix = if normalized_path.is_some() {
            &requested_reference[..end]
        } else {
            ""
        };
        let text = [
            origin_path.as_str(),
            requested_prefix,
            normalized_path.map_or("", AssetPath::as_str),
            target_identity.map_or("", |identity| identity.path().as_str()),
        ];
        let detail_plan =
            CapacityPlan::for_type::<DependencyFailureDetails>(0, 0, 1).map_err(capacity_error)?;
        let text_plans = text.map(|text| CapacityPlan::for_type::<u8>(0, 0, text.len()));
        let mut envelope = detail_plan.envelope_delta_bytes();
        for plan in &text_plans {
            let bytes = plan
                .as_ref()
                .map_err(|cause| capacity_error(*cause))?
                .envelope_delta_bytes();
            envelope = envelope
                .checked_add(bytes)
                .ok_or_else(|| capacity_error(CapacityPlanError::CapacityOverflow))?;
        }
        // One terminal-failure owner retains every backing allocation, including paths. Admission
        // precedes allocation and its reservation moves with the actual terminal cause.
        let mut reservation = exec
            .reserve_retained(ImportDimension::ScratchBytes, envelope)
            .map_err(|cause| cause.into_scope_abort_cause())?;
        let mut details = Vec::new();
        details
            .try_reserve_exact(detail_plan.allocator_additional())
            .map_err(|_| allocation_error())?;
        detail_plan
            .finish(0, details.capacity())
            .map_err(capacity_error)?;
        let path = origin_path.try_clone().map_err(|_| allocation_error())?;
        let origin = match origin_authority {
            Some(authority) => {
                DependencySourceIdentity::Asset(DependencyIdentity::new(authority.clone(), path))
            }
            None => DependencySourceIdentity::Borrowed { path },
        };
        let mut requested = String::new();
        requested
            .try_reserve_exact(requested_prefix.len())
            .map_err(|_| allocation_error())?;
        requested.push_str(requested_prefix);
        let normalized = normalized_path
            .map(AssetPath::try_clone)
            .transpose()
            .map_err(|_| allocation_error())?;
        let target = target_identity
            .map(DependencyIdentity::try_clone)
            .transpose()
            .map_err(|_| allocation_error())?;
        let capacities = [
            origin.path().capacity_bytes(),
            requested.capacity(),
            normalized.as_ref().map_or(0, AssetPath::capacity_bytes),
            target
                .as_ref()
                .map_or(0, |identity| identity.path().capacity_bytes()),
        ];
        let mut actual = u64::try_from(details.capacity())
            .ok()
            .and_then(|capacity| capacity.checked_mul(size_of::<DependencyFailureDetails>() as u64))
            .ok_or_else(|| capacity_error(CapacityPlanError::CapacityOverflow))?;
        for (plan, capacity) in text_plans.into_iter().zip(capacities) {
            plan.map_err(capacity_error)?
                .finish(0, capacity)
                .map_err(capacity_error)?;
            actual = actual
                .checked_add(capacity as u64)
                .ok_or_else(|| capacity_error(CapacityPlanError::CapacityOverflow))?;
        }
        exec.resize(&mut reservation, actual)
            .map_err(|cause| cause.into_scope_abort_cause())?;
        details.push(DependencyFailureDetails {
            origin,
            role: role.clone(),
            requested_reference: normalized_path.map(|_| requested),
            requested_reference_bytes: requested_reference.len(),
            normalized_path: normalized,
            target_identity: target,
            cause: ScopeAbortCause::DescriptorContract {
                code: "dependency-failure-context-not-attached",
            },
        });
        Ok((Self { details }, reservation))
    }
}

/// A resolver decision that binds authorization to the backend used for open.
pub struct AuthorizedDependency<'a> {
    io: &'a dyn AssetIo,
    identity: DependencyIdentity,
    stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
}

impl<'a> AuthorizedDependency<'a> {
    pub fn new(io: &'a dyn AssetIo, authority: AuthorityDomain, path: AssetPath) -> Self {
        let identity = DependencyIdentity::new(authority, path);
        Self {
            io,
            identity,
            stable_identity_schema: None,
        }
    }

    pub(crate) fn from_registered(resolution: RegisteredAssetResolution<'a>) -> Self {
        let (io, authority, stable_identity) = resolution.into_parts();
        let schema = stable_identity.schema();
        let path = stable_identity.into_value();
        Self {
            io,
            identity: DependencyIdentity::new(authority, path),
            stable_identity_schema: Some(schema),
        }
    }

    pub fn identity(&self) -> &DependencyIdentity {
        &self.identity
    }

    pub(crate) fn into_parts(
        self,
    ) -> (
        &'a dyn AssetIo,
        DependencyIdentity,
        Option<&'static StableResourceIdentitySchema>,
    ) {
        (self.io, self.identity, self.stable_identity_schema)
    }
}

/// The import session's resolver authority. Built-in profiles are the only source of admitted
/// stable semantic identity; custom implementations remain session-opaque.
#[derive(Clone, Copy)]
pub(crate) enum ResolverBinding<'a> {
    Registered(&'static RegisteredResolverProfile),
    Custom(&'a dyn DependencyResolver),
}

impl<'a> ResolverBinding<'a> {
    pub(crate) const fn registered(
        profile: &'static RegisteredResolverProfile,
    ) -> ResolverBinding<'static> {
        ResolverBinding::Registered(profile)
    }

    pub(crate) const fn custom(resolver: &'a dyn DependencyResolver) -> Self {
        Self::Custom(resolver)
    }
}

/// Authorizes a normalized logical dependency before cache lookup or backend IO.
///
/// `origin` is the immutable asset snapshot that declared `reference`. For a
/// direct dependency it is the primary asset; for a nested dependency it is
/// the already-authorized dependency snapshot supplied by the import session.
pub trait DependencyResolver: Send + Sync {
    fn authorize<'a>(
        &'a self,
        origin: &'a dyn AssetIo,
        origin_authority: &AuthorityDomain,
        origin_path: &AssetPath,
        role: &DependencyRoleId,
        reference: DependencyReference<'_>,
    ) -> Result<AuthorizedDependency<'a>, DependencyPolicyError>;
}

/// Denies every external dependency before backend IO.
#[derive(Debug, Default)]
pub struct DenyDependencies;

pub(crate) fn deny_dependency(reference: DependencyReference<'_>) -> DependencyPolicyError {
    match reference.normalized().try_clone() {
        Ok(path) => DependencyPolicyError::Denied { path },
        Err(_) => DependencyPolicyError::AllocationFailed,
    }
}

impl DependencyResolver for DenyDependencies {
    fn authorize<'a>(
        &'a self,
        _origin: &'a dyn AssetIo,
        _origin_authority: &AuthorityDomain,
        _origin_path: &AssetPath,
        _role: &DependencyRoleId,
        reference: DependencyReference<'_>,
    ) -> Result<AuthorizedDependency<'a>, DependencyPolicyError> {
        Err(deny_dependency(reference))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DependencyPolicyError {
    Denied { path: AssetPath },
    AllocationFailed,
    ResolverContract { code: &'static str },
}

impl fmt::Display for DependencyPolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Denied { path } => write!(formatter, "dependency {path} is denied by policy"),
            Self::AllocationFailed => {
                formatter.write_str("dependency policy evidence allocation failed")
            }
            Self::ResolverContract { code } => {
                write!(formatter, "dependency resolver contract failed: {code}")
            }
        }
    }
}

impl Error for DependencyPolicyError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyCacheDisposition {
    Fresh,
    Reused,
}

pub(crate) struct DependencyOriginIssuer {
    _identity: u8,
}

impl DependencyOriginIssuer {
    pub(crate) const fn new() -> Self {
        Self { _identity: 0 }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DependencyOriginNode<'scope> {
    Primary,
    Dependency {
        index: usize,
        io: &'scope dyn AssetIo,
    },
}

/// An opaque, session-issued capability naming the resource that declared a dependency.
///
/// The handle intentionally exposes no path, identity, ordering, hashing, serialization, or
/// value-revealing debug interface. It is only valid when returned to the issuing parse scope.
pub struct DependencyOrigin<'scope> {
    issuer: &'scope DependencyOriginIssuer,
    node: DependencyOriginNode<'scope>,
}

impl<'scope> DependencyOrigin<'scope> {
    pub(crate) const fn primary(issuer: &'scope DependencyOriginIssuer) -> Self {
        Self {
            issuer,
            node: DependencyOriginNode::Primary,
        }
    }

    const fn dependency(
        issuer: &'scope DependencyOriginIssuer,
        io: &'scope dyn AssetIo,
        index: usize,
    ) -> Self {
        Self {
            issuer,
            node: DependencyOriginNode::Dependency { index, io },
        }
    }

    pub(crate) fn is_issued_by(&self, issuer: &DependencyOriginIssuer) -> bool {
        std::ptr::eq(self.issuer, issuer)
    }

    pub(crate) const fn node(&self) -> DependencyOriginNode<'scope> {
        self.node
    }
}

/// Immutable bytes borrowed from one import session's dependency cache.
pub struct DependencySnapshot<'scope> {
    issuer: &'scope DependencyOriginIssuer,
    origin_io: &'scope dyn AssetIo,
    origin_node: usize,
    identity: DependencySnapshotIdentity,
    bytes: Arc<SharedDependencySnapshot>,
    cache_disposition: DependencyCacheDisposition,
    scope: PhantomData<&'scope ()>,
}

pub(crate) struct DependencySnapshotIdentity {
    exact: DependencyIdentity,
    stable_schema: Option<&'static StableResourceIdentitySchema>,
    _path_reservation: ImportStoreReservation,
}

impl DependencySnapshotIdentity {
    pub(crate) const fn new(
        exact: DependencyIdentity,
        stable_schema: Option<&'static StableResourceIdentitySchema>,
        path_reservation: ImportStoreReservation,
    ) -> Self {
        Self {
            exact,
            stable_schema,
            _path_reservation: path_reservation,
        }
    }
}

impl<'scope> DependencySnapshot<'scope> {
    pub(crate) fn new(
        issuer: &'scope DependencyOriginIssuer,
        origin_io: &'scope dyn AssetIo,
        origin_node: usize,
        identity: DependencySnapshotIdentity,
        bytes: Arc<SharedDependencySnapshot>,
        cache_disposition: DependencyCacheDisposition,
    ) -> Self {
        Self {
            issuer,
            origin_io,
            origin_node,
            identity,
            bytes,
            cache_disposition,
            scope: PhantomData,
        }
    }

    pub fn identity(&self) -> &DependencyIdentity {
        &self.identity.exact
    }

    pub(crate) const fn stable_identity_schema(
        &self,
    ) -> Option<&'static StableResourceIdentitySchema> {
        self.identity.stable_schema
    }

    /// Returns the opaque origin capability for dependencies declared by this snapshot.
    pub fn origin(&self) -> DependencyOrigin<'scope> {
        DependencyOrigin::dependency(self.issuer, self.origin_io, self.origin_node)
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.bytes()
    }

    pub(crate) fn shared_snapshot(&self) -> &Arc<SharedDependencySnapshot> {
        &self.bytes
    }

    pub const fn cache_disposition(&self) -> DependencyCacheDisposition {
        self.cache_disposition
    }

    pub fn diagnostic_source(&self) -> DiagnosticSource<'_> {
        DiagnosticSource::new(
            self.issuer,
            self.identity.exact.path(),
            self.bytes(),
            Some(self.origin_node),
        )
    }
}

pub(crate) struct SharedDependencySnapshot {
    bytes: AssetSnapshot,
    authoring_resource: AtomicU32,
    _sharing_reservation: ImportStoreReservation,
}

pub(crate) fn shared_dependency_snapshot_allocation_bytes() -> Option<usize> {
    const ARC_CONTROL_WORDS: usize = 4;
    size_of::<SharedDependencySnapshot>()
        .checked_add(size_of::<usize>().checked_mul(ARC_CONTROL_WORDS)?)
}

impl SharedDependencySnapshot {
    pub(crate) fn new(bytes: AssetSnapshot, sharing_reservation: ImportStoreReservation) -> Self {
        Self {
            bytes,
            authoring_resource: AtomicU32::new(0),
            _sharing_reservation: sharing_reservation,
        }
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.bytes.bytes()
    }

    pub(crate) fn authoring_resource(&self) -> Option<u32> {
        match self.authoring_resource.load(Ordering::Relaxed) {
            0 => None,
            id => Some(id),
        }
    }

    pub(crate) fn register_authoring_resource(&self, id: u32) {
        // This snapshot is created by one session and registration checks that session first.
        self.authoring_resource.store(id, Ordering::Relaxed);
    }
}

pub struct OptionalDependencyEvidence {
    identity: Option<DependencyIdentity>,
    normalized_path: AssetPath,
    owner: CauseOwner,
    cache_disposition: DependencyCacheDisposition,
    _identity_path_reservation: Option<ImportStoreReservation>,
    _normalized_path_reservation: Option<ImportStoreReservation>,
}

impl fmt::Debug for OptionalDependencyEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OptionalDependencyEvidence")
            .field("identity", &self.identity)
            .field("normalized_path", &self.normalized_path)
            .field("owner", &self.owner)
            .field("cache_disposition", &self.cache_disposition)
            .field(
                "identity_path_reserved",
                &self._identity_path_reservation.is_some(),
            )
            .field(
                "normalized_path_reserved",
                &self._normalized_path_reservation.is_some(),
            )
            .finish()
    }
}

impl OptionalDependencyEvidence {
    pub(crate) fn new(
        identity: Option<DependencyIdentity>,
        normalized_path: AssetPath,
        owner: CauseOwner,
        cache_disposition: DependencyCacheDisposition,
        identity_path_reservation: Option<ImportStoreReservation>,
        normalized_path_reservation: ImportStoreReservation,
    ) -> Self {
        Self {
            identity,
            normalized_path,
            owner,
            cache_disposition,
            _identity_path_reservation: identity_path_reservation,
            _normalized_path_reservation: Some(normalized_path_reservation),
        }
    }

    pub fn identity(&self) -> Option<&DependencyIdentity> {
        self.identity.as_ref()
    }

    pub fn normalized_path(&self) -> &AssetPath {
        &self.normalized_path
    }

    pub fn owner(&self) -> &CauseOwner {
        &self.owner
    }

    pub const fn cache_disposition(&self) -> DependencyCacheDisposition {
        self.cache_disposition
    }
}

pub struct DependencyOutcome<'scope> {
    inner: DependencyOutcomeKind<'scope>,
}

#[allow(
    clippy::large_enum_variant,
    reason = "linear snapshot and optional evidence retain their admitted path owners without another failure-path allocation"
)]
enum DependencyOutcomeKind<'scope> {
    Available(DependencySnapshot<'scope>),
    Unavailable(OptionalDependencyEvidence),
}

impl<'scope> DependencyOutcome<'scope> {
    pub(crate) fn available(snapshot: DependencySnapshot<'scope>) -> Self {
        Self {
            inner: DependencyOutcomeKind::Available(snapshot),
        }
    }

    pub(crate) fn unavailable(evidence: OptionalDependencyEvidence) -> Self {
        Self {
            inner: DependencyOutcomeKind::Unavailable(evidence),
        }
    }

    pub fn snapshot(&self) -> Option<&DependencySnapshot<'scope>> {
        match &self.inner {
            DependencyOutcomeKind::Available(snapshot) => Some(snapshot),
            DependencyOutcomeKind::Unavailable(_) => None,
        }
    }

    pub fn unavailable_evidence(&self) -> Option<&OptionalDependencyEvidence> {
        match &self.inner {
            DependencyOutcomeKind::Available(_) => None,
            DependencyOutcomeKind::Unavailable(evidence) => Some(evidence),
        }
    }

    /// Consumes the outcome, preserving ownership of either the admitted snapshot or its
    /// structured unavailable evidence.
    #[allow(
        clippy::result_large_err,
        reason = "dependency evidence remains inline so unavailable outcomes need no failure-path allocation"
    )]
    pub fn into_result(self) -> Result<DependencySnapshot<'scope>, OptionalDependencyEvidence> {
        match self.inner {
            DependencyOutcomeKind::Available(snapshot) => Ok(snapshot),
            DependencyOutcomeKind::Unavailable(evidence) => Err(evidence),
        }
    }
}

pub(crate) const DEPENDENCY_INDEX_EMPTY: usize = usize::MAX;
const DEPENDENCY_INDEX_TOMBSTONE: usize = usize::MAX - 1;
const MIN_DEPENDENCY_INDEX_SLOTS: usize = 8;
const DEPENDENCY_INDEX_INIT_CHUNK_SLOTS: usize = 256;

fn charge_cache_work(
    exec: &mut ImportRootExecution<'_, '_>,
    amount: u64,
) -> Result<(), ScopeAbortCause> {
    exec.poll()
        .map_err(|cause| cause.into_scope_abort_cause())?;
    let group = [ImportDimension::WorkUnits];
    exec.charge_attempted_group(group, [amount])
        .map_err(|cause| cause.into_scope_abort_cause())?;
    exec.complete_observed_group(group, [amount])
        .map_err(|cause| cause.into_scope_abort_cause())
}

pub(crate) struct DependencyCache {
    entries: Vec<DependencyCacheRecordSlot>,
    entry_count: usize,
    free_entry: Option<usize>,
    entry_capacity_reservation: Option<ImportStoreReservation>,
    index: DependencyIndex,
}

impl DependencyCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            entry_count: 0,
            free_entry: None,
            entry_capacity_reservation: None,
            index: DependencyIndex::new(),
        }
    }

    pub(crate) fn get(
        &self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
    ) -> Result<Option<(usize, &DependencyCacheEntry)>, ScopeAbortCause> {
        let Some(index) = self.controlled_record_index(exec, identity)? else {
            return Ok(None);
        };
        let Some(DependencyCacheRecordSlot::Occupied(record)) = self.entries.get(index) else {
            debug_assert!(false, "dependency index points at a vacant record slot");
            return Ok(None);
        };
        Ok(Some((index, &record.entry)))
    }

    /// Looks up a record with one interruptible graph-work action per examined slot.
    /// Callers still decide whether the record's acquisition state is usable.
    pub(crate) fn controlled_record_index(
        &self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
    ) -> Result<Option<usize>, ScopeAbortCause> {
        Ok(self.probe_identity(exec, identity)?.record_index)
    }

    pub(crate) fn capacity_plan(
        &self,
    ) -> Result<DependencyCacheCapacityPlan, DependencyCacheCapacityError> {
        let entry_replacement = if self.free_entry.is_none()
            && self.entries.len() == self.entries.capacity()
        {
            let required_capacity = self.entries.len().checked_add(1).ok_or(
                DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Entries,
                    cause: CapacityPlanError::CapacityOverflow,
                },
            )?;
            Some(
                ReplacementCapacityPlan::for_type::<DependencyCacheRecordSlot>(
                    self.entries.len(),
                    self.entries.capacity(),
                    required_capacity,
                )
                .map_err(|cause| DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Entries,
                    cause,
                })?,
            )
        } else {
            None
        };
        let index_slots = self.index_slots_for_next_entry()?;
        let index_replacement = index_slots
            .map(|slots| {
                CapacityPlan::for_type::<usize>(0, 0, slots)
                    .map(|allocation| DependencyIndexReplacementPlan { slots, allocation })
            })
            .transpose()
            .map_err(|cause| DependencyCacheCapacityError::Capacity {
                storage: DependencyCacheStorage::Index,
                cause,
            })?;

        Ok(DependencyCacheCapacityPlan {
            entry_len: self.entries.len(),
            entry_capacity: self.entries.capacity(),
            entry_count: self.entry_count,
            free_entry: self.free_entry,
            index_len: self.index.slots.len(),
            index_capacity: self.index.slots.capacity(),
            index_tombstones: self.index.tombstones,
            entry_replacement,
            index_replacement,
        })
    }

    pub(crate) fn apply_capacity_plan(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        plan: DependencyCacheCapacityPlan,
    ) -> Result<DependencyCacheCapacityActual, DependencyCacheCapacityError> {
        plan.verify(self)?;
        exec.poll()
            .map_err(|cause| DependencyCacheCapacityError::Work(cause.into_scope_abort_cause()))?;

        // Qualify complete replacements before mutating either live container.
        let (mut replacement_index, index_retained_bytes) = if let Some(index_plan) =
            plan.index_replacement
        {
            let mut slots = Vec::new();
            index_plan
                .allocation
                .verify_preflight(slots.len(), slots.capacity())
                .map_err(|cause| DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Index,
                    cause,
                })?;
            slots
                .try_reserve_exact(index_plan.allocation.allocator_additional())
                .map_err(|_| DependencyCacheCapacityError::Allocation {
                    storage: DependencyCacheStorage::Index,
                })?;
            let actual = index_plan
                .allocation
                .finish(slots.len(), slots.capacity())
                .map_err(|cause| DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Index,
                    cause,
                })?;
            while slots.len() < index_plan.slots {
                let count = (index_plan.slots - slots.len()).min(DEPENDENCY_INDEX_INIT_CHUNK_SLOTS);
                charge_cache_work(exec, count as u64)
                    .map_err(DependencyCacheCapacityError::Work)?;
                slots.resize(slots.len() + count, DEPENDENCY_INDEX_EMPTY);
            }
            (Some(slots), Some(actual))
        } else {
            (None, None)
        };

        let (mut replacement_entries, entry_retained_bytes) =
            if let Some(entry_plan) = plan.entry_replacement {
                entry_plan
                    .verify_source(self.entries.len(), self.entries.capacity())
                    .map_err(|cause| DependencyCacheCapacityError::Capacity {
                        storage: DependencyCacheStorage::Entries,
                        cause,
                    })?;
                let candidate_plan = entry_plan.candidate();
                let mut entries = Vec::new();
                candidate_plan
                    .verify_preflight(entries.len(), entries.capacity())
                    .map_err(|cause| DependencyCacheCapacityError::Capacity {
                        storage: DependencyCacheStorage::Entries,
                        cause,
                    })?;
                entries
                    .try_reserve_exact(candidate_plan.allocator_additional())
                    .map_err(|_| DependencyCacheCapacityError::Allocation {
                        storage: DependencyCacheStorage::Entries,
                    })?;
                let actual = candidate_plan
                    .finish(entries.len(), entries.capacity())
                    .map_err(|cause| DependencyCacheCapacityError::Capacity {
                        storage: DependencyCacheStorage::Entries,
                        cause,
                    })?;
                (Some(entries), Some(actual))
            } else {
                (None, None)
            };

        if let Some(slots) = replacement_index.as_mut() {
            self.rebuild_index(exec, slots)?;
        }
        if replacement_entries.is_some() {
            let moved_records = u64::try_from(self.entries.len()).map_err(|_| {
                DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Entries,
                    cause: CapacityPlanError::CapacityOverflow,
                }
            })?;
            // The known-length bulk move has no fallible step once the live records move.
            charge_cache_work(exec, moved_records).map_err(DependencyCacheCapacityError::Work)?;
        }
        exec.poll()
            .map_err(|cause| DependencyCacheCapacityError::Work(cause.into_scope_abort_cause()))?;

        // Candidate initialization, reinsertion, and move admission all precede this commit.
        if let Some(slots) = replacement_index {
            self.index.install(slots);
        }
        if let Some(entries) = replacement_entries.as_mut() {
            entries.append(&mut self.entries);
            std::mem::swap(&mut self.entries, entries);
        }

        Ok(DependencyCacheCapacityActual {
            entry_retained_bytes,
            index_retained_bytes,
        })
    }

    pub(crate) fn take_capacity_reservation(
        &mut self,
        storage: DependencyCacheStorage,
    ) -> Option<ImportStoreReservation> {
        match storage {
            DependencyCacheStorage::Entries => self.entry_capacity_reservation.take(),
            DependencyCacheStorage::Index => self.index.capacity_reservation.take(),
        }
    }

    pub(crate) fn retain_capacity_reservation(
        &mut self,
        storage: DependencyCacheStorage,
        reservation: Option<ImportStoreReservation>,
    ) {
        match storage {
            DependencyCacheStorage::Entries => self.entry_capacity_reservation = reservation,
            DependencyCacheStorage::Index => self.index.capacity_reservation = reservation,
        }
    }

    pub(crate) fn mark_resolving(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: DependencyIdentity,
        identity_path_reservation: ImportStoreReservation,
    ) -> Result<bool, ScopeAbortCause> {
        let probe = self.probe_identity(exec, &identity)?;
        if probe.record_index.is_some() {
            return Ok(false);
        }
        let Some(index_slot) = probe.insertion_slot else {
            return Err(ScopeAbortCause::Allocation {
                resource: "dependency-cache-entry",
            });
        };
        let record = DependencyCacheRecord {
            identity,
            entry: DependencyCacheEntry::Resolving,
            _identity_path_reservation: identity_path_reservation,
        };
        let record_index = if let Some(index) = self.free_entry {
            let Some(slot) = self.entries.get_mut(index) else {
                return Err(ScopeAbortCause::DescriptorContract {
                    code: "dependency-cache-free-entry-invalid",
                });
            };
            let DependencyCacheRecordSlot::Vacant { next } = slot else {
                return Err(ScopeAbortCause::DescriptorContract {
                    code: "dependency-cache-free-entry-invalid",
                });
            };
            self.free_entry = *next;
            *slot = DependencyCacheRecordSlot::Occupied(record);
            index
        } else {
            if self.entries.len() == self.entries.capacity() {
                return Err(ScopeAbortCause::Allocation {
                    resource: "dependency-cache-entry",
                });
            }
            let index = self.entries.len();
            self.entries
                .push(DependencyCacheRecordSlot::Occupied(record));
            index
        };
        self.index.occupy(index_slot, record_index);
        self.entry_count += 1;
        Ok(true)
    }

    pub(crate) fn store_available(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
        bytes: Arc<SharedDependencySnapshot>,
        stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    ) -> Result<Option<usize>, ScopeAbortCause> {
        let Some(index) = self.controlled_record_index(exec, identity)? else {
            return Ok(None);
        };
        let Some(DependencyCacheRecordSlot::Occupied(record)) = self.entries.get_mut(index) else {
            return Ok(None);
        };
        let entry = &mut record.entry;
        let DependencyCacheEntry::Resolving = entry else {
            return Ok(None);
        };
        *entry = DependencyCacheEntry::Available(CachedDependencySnapshot {
            bytes,
            stable_identity_schema,
        });
        Ok(Some(index))
    }

    pub(crate) fn available_identity(&self, index: usize) -> Option<&DependencyIdentity> {
        self.available_snapshot(index).map(|(identity, _)| identity)
    }

    pub(crate) fn available_snapshot(
        &self,
        index: usize,
    ) -> Option<(&DependencyIdentity, &CachedDependencySnapshot)> {
        let DependencyCacheRecordSlot::Occupied(record) = self.entries.get(index)? else {
            return None;
        };
        match &record.entry {
            DependencyCacheEntry::Available(snapshot) => Some((&record.identity, snapshot)),
            DependencyCacheEntry::Resolving | DependencyCacheEntry::Failed(_) => None,
        }
    }

    pub(crate) fn store_failed(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
        cause: ScopeAbortCause,
        stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    ) -> Result<usize, ScopeAbortCause> {
        let Some(index) = self.controlled_record_index(exec, identity)? else {
            return Err(ScopeAbortCause::DescriptorContract {
                code: "dependency-cache-transition-missing",
            });
        };
        let Some(DependencyCacheRecordSlot::Occupied(record)) = self.entries.get_mut(index) else {
            return Err(ScopeAbortCause::DescriptorContract {
                code: "dependency-cache-transition-missing",
            });
        };
        let entry = &mut record.entry;
        let DependencyCacheEntry::Resolving = entry else {
            return Err(ScopeAbortCause::DescriptorContract {
                code: "dependency-cache-transition-missing",
            });
        };
        let failure = CachedDependencyFailure::try_new(cause, stable_identity_schema)?;
        *entry = DependencyCacheEntry::Failed(failure);
        Ok(index)
    }

    pub(crate) fn failed(&self, index: usize) -> Option<&CachedDependencyFailure> {
        match self.entries.get(index) {
            Some(DependencyCacheRecordSlot::Occupied(record)) => match &record.entry {
                DependencyCacheEntry::Failed(failure) => Some(failure),
                DependencyCacheEntry::Resolving | DependencyCacheEntry::Available(_) => None,
            },
            Some(DependencyCacheRecordSlot::Vacant { .. }) | None => None,
        }
    }

    pub(crate) fn remove_resolving(
        &mut self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
    ) -> Result<bool, ScopeAbortCause> {
        let probe = self.probe_identity(exec, identity)?;
        let (Some(record_index), Some(index_slot)) = (probe.record_index, probe.matched_slot)
        else {
            return Ok(false);
        };
        let Some(slot) = self.entries.get_mut(record_index) else {
            return Ok(false);
        };
        let DependencyCacheRecordSlot::Occupied(record) = slot else {
            return Ok(false);
        };
        if !matches!(&record.entry, DependencyCacheEntry::Resolving) {
            return Ok(false);
        }
        *slot = DependencyCacheRecordSlot::Vacant {
            next: self.free_entry,
        };
        self.free_entry = Some(record_index);
        self.entry_count -= 1;
        self.index.remove(index_slot);
        Ok(true)
    }

    fn probe_identity(
        &self,
        exec: &mut ImportRootExecution<'_, '_>,
        identity: &DependencyIdentity,
    ) -> Result<DependencyIndexProbe, ScopeAbortCause> {
        let Some(hash_builder) = self.index.hash_builder.as_ref() else {
            return Ok(DependencyIndexProbe::empty());
        };
        DependencyIndex::try_probe_slots(
            &self.index.slots,
            hash_builder,
            identity,
            |record_index| {
                self.entries
                    .get(record_index)
                    .and_then(DependencyCacheRecordSlot::record)
                    .is_some_and(|record| &record.identity == identity)
            },
            || charge_cache_work(exec, 1),
        )
    }

    fn index_slots_for_next_entry(&self) -> Result<Option<usize>, DependencyCacheCapacityError> {
        let next_count =
            self.entry_count
                .checked_add(1)
                .ok_or(DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Index,
                    cause: CapacityPlanError::CapacityOverflow,
                })?;
        let minimum_slots =
            next_count
                .checked_mul(2)
                .ok_or(DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Index,
                    cause: CapacityPlanError::CapacityOverflow,
                })?;
        if self.index.slots.len() < minimum_slots {
            return minimum_slots
                .max(MIN_DEPENDENCY_INDEX_SLOTS)
                .checked_next_power_of_two()
                .map(Some)
                .ok_or(DependencyCacheCapacityError::Capacity {
                    storage: DependencyCacheStorage::Index,
                    cause: CapacityPlanError::CapacityOverflow,
                });
        }
        let occupied_slots = self
            .entry_count
            .checked_add(self.index.tombstones)
            .and_then(|count| count.checked_add(1))
            .and_then(|count| count.checked_mul(2))
            .ok_or(DependencyCacheCapacityError::Capacity {
                storage: DependencyCacheStorage::Index,
                cause: CapacityPlanError::CapacityOverflow,
            })?;
        Ok((occupied_slots > self.index.slots.len()).then_some(self.index.slots.len()))
    }

    fn rebuild_index(
        &self,
        exec: &mut ImportRootExecution<'_, '_>,
        slots: &mut [usize],
    ) -> Result<(), DependencyCacheCapacityError> {
        let Some(hash_builder) = self.index.hash_builder.as_ref() else {
            return Ok(());
        };
        for (record_index, slot) in self.entries.iter().enumerate() {
            charge_cache_work(exec, 1).map_err(DependencyCacheCapacityError::Work)?;
            let DependencyCacheRecordSlot::Occupied(record) = slot else {
                continue;
            };
            let probe = DependencyIndex::try_probe_slots(
                slots,
                hash_builder,
                &record.identity,
                |_| false,
                || charge_cache_work(exec, 1),
            )
            .map_err(DependencyCacheCapacityError::Work)?;
            let Some(index_slot) = probe.insertion_slot else {
                return Err(DependencyCacheCapacityError::IndexContract);
            };
            slots[index_slot] = record_index;
        }
        Ok(())
    }
}

// The cache reservation covers `size_of::<DependencyCacheRecordSlot>()` for
// every slot. Keeping the bounded failure evidence inline avoids a second,
// unmetered heap allocation for occupied records.
#[allow(clippy::large_enum_variant)]
enum DependencyCacheRecordSlot {
    Occupied(DependencyCacheRecord),
    Vacant { next: Option<usize> },
}

impl DependencyCacheRecordSlot {
    fn record(&self) -> Option<&DependencyCacheRecord> {
        match self {
            Self::Occupied(record) => Some(record),
            Self::Vacant { .. } => None,
        }
    }
}

struct DependencyCacheRecord {
    identity: DependencyIdentity,
    entry: DependencyCacheEntry,
    _identity_path_reservation: ImportStoreReservation,
}

pub(crate) struct DependencyIndex {
    slots: Vec<usize>,
    tombstones: usize,
    hash_builder: Option<RandomState>,
    capacity_reservation: Option<ImportStoreReservation>,
}

impl DependencyIndex {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            tombstones: 0,
            hash_builder: None,
            capacity_reservation: None,
        }
    }

    fn install(&mut self, slots: Vec<usize>) {
        // The first admitted table starts empty. Rebuilds keep the existing seed.
        self.hash_builder.get_or_insert_with(RandomState::new);
        self.slots = slots;
        self.tombstones = 0;
    }

    #[cfg(test)]
    fn probe(
        &self,
        identity: &DependencyIdentity,
        matches: impl FnMut(usize) -> bool,
    ) -> DependencyIndexProbe {
        Self::probe_slots(
            &self.slots,
            self.hash_builder.as_ref().unwrap(),
            identity,
            matches,
        )
    }

    #[cfg(test)]
    fn probe_slots(
        slots: &[usize],
        hash_builder: &RandomState,
        identity: &DependencyIdentity,
        matches: impl FnMut(usize) -> bool,
    ) -> DependencyIndexProbe {
        match Self::try_probe_slots(slots, hash_builder, identity, matches, || {
            Ok::<(), Infallible>(())
        }) {
            Ok(probe) => probe,
            Err(never) => match never {},
        }
    }

    fn try_probe_slots<E>(
        slots: &[usize],
        hash_builder: &RandomState,
        identity: &DependencyIdentity,
        mut matches: impl FnMut(usize) -> bool,
        mut before_probe: impl FnMut() -> Result<(), E>,
    ) -> Result<DependencyIndexProbe, E> {
        if slots.is_empty() {
            return Ok(DependencyIndexProbe::empty());
        }
        Self::try_probe_hashed_slots(
            slots,
            hash_builder.hash_one(identity),
            &mut before_probe,
            |before_probe| before_probe(),
            |_, record| Ok(matches(record)),
        )
    }

    /// Probes caller-owned slots, admitting each visit before accessing its slot or record.
    pub(crate) fn try_probe_hashed_slots<S, E>(
        slots: &[usize],
        hash: u64,
        state: &mut S,
        mut before_probe: impl FnMut(&mut S) -> Result<(), E>,
        mut matches: impl FnMut(&mut S, usize) -> Result<bool, E>,
    ) -> Result<DependencyIndexProbe, E> {
        if slots.is_empty() {
            return Ok(DependencyIndexProbe::empty());
        }
        debug_assert!(slots.len().is_power_of_two());
        let mask = slots.len() - 1;
        let mut slot = hash as usize & mask;
        let mut first_tombstone = None;
        for probes in 1..=slots.len() {
            before_probe(state)?;
            match slots[slot] {
                DEPENDENCY_INDEX_EMPTY => {
                    return Ok(DependencyIndexProbe {
                        record_index: None,
                        matched_slot: None,
                        insertion_slot: Some(first_tombstone.unwrap_or(slot)),
                        _probes: probes,
                    });
                }
                DEPENDENCY_INDEX_TOMBSTONE => {
                    first_tombstone.get_or_insert(slot);
                }
                record_index if matches(state, record_index)? => {
                    return Ok(DependencyIndexProbe {
                        record_index: Some(record_index),
                        matched_slot: Some(slot),
                        insertion_slot: None,
                        _probes: probes,
                    });
                }
                _ => {}
            }
            slot = (slot + 1) & mask;
        }
        Ok(DependencyIndexProbe {
            record_index: None,
            matched_slot: None,
            insertion_slot: first_tombstone,
            _probes: slots.len(),
        })
    }

    fn occupy(&mut self, slot: usize, record_index: usize) {
        if self.slots[slot] == DEPENDENCY_INDEX_TOMBSTONE {
            self.tombstones -= 1;
        }
        self.slots[slot] = record_index;
    }

    fn remove(&mut self, slot: usize) {
        debug_assert!(self.slots[slot] < DEPENDENCY_INDEX_TOMBSTONE);
        self.slots[slot] = DEPENDENCY_INDEX_TOMBSTONE;
        self.tombstones += 1;
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DependencyIndexProbe {
    pub(crate) record_index: Option<usize>,
    matched_slot: Option<usize>,
    pub(crate) insertion_slot: Option<usize>,
    _probes: usize,
}

impl DependencyIndexProbe {
    const fn empty() -> Self {
        Self {
            record_index: None,
            matched_slot: None,
            insertion_slot: None,
            _probes: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DependencyCacheStorage {
    Entries,
    Index,
}

#[derive(Debug)]
pub(crate) enum DependencyCacheCapacityError {
    Work(ScopeAbortCause),
    Capacity {
        storage: DependencyCacheStorage,
        cause: CapacityPlanError,
    },
    Allocation {
        storage: DependencyCacheStorage,
    },
    Stale,
    IndexContract,
}

#[derive(Clone, Copy)]
struct DependencyIndexReplacementPlan {
    slots: usize,
    allocation: CapacityPlan,
}

#[derive(Clone, Copy)]
pub(crate) struct DependencyCacheCapacityPlan {
    entry_len: usize,
    entry_capacity: usize,
    entry_count: usize,
    free_entry: Option<usize>,
    index_len: usize,
    index_capacity: usize,
    index_tombstones: usize,
    entry_replacement: Option<ReplacementCapacityPlan>,
    index_replacement: Option<DependencyIndexReplacementPlan>,
}

impl DependencyCacheCapacityPlan {
    pub(crate) const fn requires_apply(self) -> bool {
        self.entry_replacement.is_some() || self.index_replacement.is_some()
    }

    pub(crate) fn temporary_envelope_bytes(self, storage: DependencyCacheStorage) -> u64 {
        match storage {
            DependencyCacheStorage::Entries => self
                .entry_replacement
                .map_or(0, ReplacementCapacityPlan::candidate_envelope_bytes),
            DependencyCacheStorage::Index => self.index_replacement.map_or(0, |replacement| {
                replacement.allocation.envelope_delta_bytes()
            }),
        }
    }

    fn verify(self, cache: &DependencyCache) -> Result<(), DependencyCacheCapacityError> {
        if self.entry_len != cache.entries.len()
            || self.entry_capacity != cache.entries.capacity()
            || self.entry_count != cache.entry_count
            || self.free_entry != cache.free_entry
            || self.index_len != cache.index.slots.len()
            || self.index_capacity != cache.index.slots.capacity()
            || self.index_tombstones != cache.index.tombstones
        {
            return Err(DependencyCacheCapacityError::Stale);
        }
        Ok(())
    }
}

pub(crate) struct DependencyCacheCapacityActual {
    entry_retained_bytes: Option<u64>,
    index_retained_bytes: Option<u64>,
}

impl DependencyCacheCapacityActual {
    pub(crate) const fn retained_bytes(&self, storage: DependencyCacheStorage) -> Option<u64> {
        match storage {
            DependencyCacheStorage::Entries => self.entry_retained_bytes,
            DependencyCacheStorage::Index => self.index_retained_bytes,
        }
    }
}

pub(crate) enum DependencyCacheEntry {
    Resolving,
    Available(CachedDependencySnapshot),
    Failed(CachedDependencyFailure),
}

pub(crate) struct CachedDependencySnapshot {
    pub(crate) bytes: Arc<SharedDependencySnapshot>,
    pub(crate) stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
}

/// The first immutable unavailable result published for one physical dependency identity.
///
/// Construction accepts only failures that may be reused under the same authority-qualified cache
/// key. Trusted-backend contract failures and other session-terminal causes never enter this type.
#[derive(Debug)]
pub(crate) struct CachedDependencyFailure {
    cause: ScopeAbortCause,
    unavailable: CachedDependencyUnavailable,
    stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CachedDependencyUnavailable {
    EnvironmentDependent { code: CachedDependencyIoCode },
    AcquisitionBudget,
    ProcessState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CachedDependencyIoCode {
    Missing,
    OpenFailed,
    ReadFailed,
}

impl CachedDependencyFailure {
    fn try_new(
        cause: ScopeAbortCause,
        stable_identity_schema: Option<&'static StableResourceIdentitySchema>,
    ) -> Result<Self, ScopeAbortCause> {
        let unavailable = match &cause {
            ScopeAbortCause::AssetOpen(error) => {
                let code = if matches!(error.kind(), AssetOpenErrorKind::NotFound) {
                    CachedDependencyIoCode::Missing
                } else {
                    CachedDependencyIoCode::OpenFailed
                };
                CachedDependencyUnavailable::EnvironmentDependent { code }
            }
            ScopeAbortCause::AssetRead(error)
                if !matches!(error.kind(), AssetReadErrorKind::ContractViolation(_)) =>
            {
                let code = CachedDependencyIoCode::ReadFailed;
                CachedDependencyUnavailable::EnvironmentDependent { code }
            }
            ScopeAbortCause::Ledger(LedgerCause::LimitExceeded { .. })
            | ScopeAbortCause::ResourceLimit { .. } => {
                CachedDependencyUnavailable::AcquisitionBudget
            }
            ScopeAbortCause::Allocation { .. } => CachedDependencyUnavailable::ProcessState,
            _ => return Err(cause),
        };
        Ok(Self {
            cause,
            unavailable,
            stable_identity_schema,
        })
    }

    pub(crate) const fn cause(&self) -> &ScopeAbortCause {
        &self.cause
    }

    pub(crate) const fn unavailable(&self) -> CachedDependencyUnavailable {
        self.unavailable
    }

    pub(crate) const fn stable_identity_schema(
        &self,
    ) -> Option<&'static StableResourceIdentitySchema> {
        self.stable_identity_schema
    }

    pub(crate) fn cloned_scope_cause(&self) -> ScopeAbortCause {
        match &self.cause {
            ScopeAbortCause::AssetOpen(error) => ScopeAbortCause::AssetOpen(error.clone()),
            ScopeAbortCause::AssetRead(error) => ScopeAbortCause::AssetRead(error.clone()),
            ScopeAbortCause::Ledger(cause @ LedgerCause::LimitExceeded { .. }) => {
                ScopeAbortCause::Ledger(cause.clone())
            }
            ScopeAbortCause::ResourceLimit { resource, limit } => ScopeAbortCause::ResourceLimit {
                resource,
                limit: *limit,
            },
            ScopeAbortCause::Allocation { resource } => ScopeAbortCause::Allocation { resource },
            _ => unreachable!("CachedDependencyFailure accepts only reusable dependency causes"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{ImportDimension, ImportOperationControl};
    use crate::limits::ResourceLimits;
    use crate::metered_storage::AccountedVec;
    use crate::store::{ImportStoreSessionOwner, try_import_store_plan};
    use baozi_io::{
        AssetOpenError, AssetOpenStage, AssetReadContractViolation, AssetReadError, MemoryAssetIo,
    };
    use baozi_operation::{CancellationSignal, ControlCause, CounterClass, DimensionPolicy};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CancelOnPoll {
        calls: Arc<AtomicUsize>,
        cancel_at: Arc<AtomicUsize>,
    }

    impl CancellationSignal for CancelOnPoll {
        fn is_cancelled(&self) -> bool {
            self.calls.fetch_add(1, Ordering::AcqRel) + 1 >= self.cancel_at.load(Ordering::Acquire)
        }
    }

    struct StoreHarness {
        owner: ImportStoreSessionOwner,
    }

    impl StoreHarness {
        fn with_control(control: ImportOperationControl) -> Self {
            let limits = ResourceLimits::default();
            let plan = try_import_store_plan(&limits).expect("test import store plan is valid");

            let owner = ImportStoreSessionOwner::try_new(control, plan)
                .expect("test import store owner must start");
            Self { owner }
        }
    }

    fn with_store_body(
        control: ImportOperationControl,
        body: impl for<'op> FnOnce(&mut ImportRootExecution<'_, 'op>),
    ) {
        let mut store = StoreHarness::with_control(control);
        store
            .owner
            .with_root_execution(|exec| {
                let baseline = ImportDimension::ALL
                    .map(|dimension| exec.dimension_state(dimension).unwrap().live_bytes());
                body(exec);
                let after = ImportDimension::ALL
                    .map(|dimension| exec.dimension_state(dimension).unwrap().live_bytes());
                assert_eq!(after, baseline);
                Ok::<_, crate::store::ImportStoreHostError>(())
            })
            .unwrap();
    }

    fn reserve_scratch(
        exec: &mut ImportRootExecution<'_, '_>,
        bytes: u64,
    ) -> ImportStoreReservation {
        exec.reserve(ImportDimension::ScratchBytes, bytes)
            .expect("test scratch reservation must be admitted")
    }

    fn live_scratch_bytes(exec: &ImportRootExecution<'_, '_>) -> u64 {
        exec.dimension_state(ImportDimension::ScratchBytes)
            .expect("test scratch dimension must remain observable")
            .live_bytes()
    }

    fn prepare_cache_capacity(exec: &mut ImportRootExecution<'_, '_>, cache: &mut DependencyCache) {
        let plan = cache.capacity_plan().unwrap();
        if !plan.requires_apply() {
            return;
        }
        // Existing reservations stay attached while replacement buffers are admitted.
        let mut candidates = [
            DependencyCacheStorage::Entries,
            DependencyCacheStorage::Index,
        ]
        .map(|storage| {
            let bytes = plan.temporary_envelope_bytes(storage);
            (storage, (bytes != 0).then(|| reserve_scratch(exec, bytes)))
        });
        let actual = cache.apply_capacity_plan(exec, plan).unwrap();
        for (storage, candidate) in &mut candidates {
            if let Some(bytes) = actual.retained_bytes(*storage) {
                let mut reservation = candidate.take().unwrap();
                exec.resize(&mut reservation, bytes).unwrap();
                cache.retain_capacity_reservation(*storage, Some(reservation));
            }
        }
    }

    fn indexed_identity(
        authority: &AuthorityDomain,
        prefix: &str,
        index: usize,
    ) -> DependencyIdentity {
        let path = AssetPath::new(format!("assets/{prefix}-{index:05}.bin"))
            .expect("generated dependency path must be valid");
        DependencyIdentity::new(authority.clone(), path)
    }

    fn missing_dependency_cause() -> ScopeAbortCause {
        ScopeAbortCause::AssetOpen(AssetOpenError::new(
            AssetOpenStage::Open,
            AssetOpenErrorKind::NotFound,
        ))
    }

    fn cache_with_records(
        exec: &mut ImportRootExecution<'_, '_>,
        count: usize,
        authority: &AuthorityDomain,
        hash_builder: &RandomState,
    ) -> (DependencyCache, Vec<DependencyIdentity>) {
        let identities = (0..count)
            .map(|index| indexed_identity(authority, "cache-work", index))
            .collect::<Vec<_>>();
        let mut cache = DependencyCache::new();
        cache.index.hash_builder = Some(hash_builder.clone());
        for identity in &identities {
            prepare_cache_capacity(exec, &mut cache);
            let reservation = reserve_scratch(exec, identity.path().as_str().len() as u64);
            assert!(
                cache
                    .mark_resolving(exec, identity.try_clone().unwrap(), reservation,)
                    .unwrap()
            );
        }
        // An available origin must survive every subsequent candidate failure unchanged.
        let snapshot = Arc::new(SharedDependencySnapshot::new(
            AssetSnapshot::Metered(AccountedVec::new()),
            reserve_scratch(
                exec,
                shared_dependency_snapshot_allocation_bytes().unwrap() as u64,
            ),
        ));
        assert_eq!(
            cache
                .store_available(exec, &identities[0], snapshot, None)
                .unwrap(),
            Some(0)
        );
        (cache, identities)
    }

    #[test]
    fn cache_operations_reject_budget_and_cancellation_before_the_next_probe() {
        for cancel in [false, true] {
            for completed in [0_u64, 2] {
                for operation in ["get", "insert", "available", "failed", "remove"] {
                    let calls = Arc::new(AtomicUsize::new(0));
                    let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
                    with_store_body(
                        ImportOperationControl::default().with_cancellation(CancelOnPoll {
                            calls: Arc::clone(&calls),
                            cancel_at: Arc::clone(&cancel_at),
                        }),
                        |exec| {
                            let authority = AuthorityDomain::new();
                            let mut cache = DependencyCache::new();
                            prepare_cache_capacity(exec, &mut cache);
                            let mask = cache.index.slots.len() - 1;
                            let hash_builder = cache.index.hash_builder.as_ref().unwrap();
                            // Four real keys with one home slot make early and late failures
                            // deterministic after key selection, regardless of RandomState's seed.
                            let identities = (0..10_000)
                                .map(|index| indexed_identity(&authority, "collision", index))
                                .filter(|identity| {
                                    hash_builder.hash_one(identity) as usize & mask == 0
                                })
                                .take(4)
                                .collect::<Vec<_>>();
                            assert_eq!(identities.len(), 4);
                            for identity in &identities[..3] {
                                prepare_cache_capacity(exec, &mut cache);
                                let reservation =
                                    reserve_scratch(exec, identity.path().as_str().len() as u64);
                                assert!(
                                    cache
                                        .mark_resolving(
                                            exec,
                                            identity.try_clone().unwrap(),
                                            reservation,
                                        )
                                        .unwrap()
                                );
                            }
                            let original_slots = cache.index.slots.clone();
                            let baseline = live_scratch_bytes(exec);
                            // Fixture allocations must finish before cancellation is armed. The cache
                            // operation, rather than its independent input preparation, is the frontier.
                            let mut insertion_reservation = (operation == "insert").then(|| {
                                reserve_scratch(exec, identities[3].path().as_str().len() as u64)
                            });
                            let mut available_snapshot = (operation == "available").then(|| {
                                Arc::new(SharedDependencySnapshot::new(
                                    AssetSnapshot::Metered(AccountedVec::new()),
                                    reserve_scratch(
                                        exec,
                                        shared_dependency_snapshot_allocation_bytes().unwrap()
                                            as u64,
                                    ),
                                ))
                            });
                            let before = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
                            if cancel {
                                cancel_at.store(
                                    calls.load(Ordering::Acquire) + completed as usize + 1,
                                    Ordering::Release,
                                );
                            } else {
                                exec.tighten_dimension_policy(
                                    ImportDimension::WorkUnits,
                                    DimensionPolicy::counter(
                                        u64::MAX,
                                        before.consumed() + completed,
                                    ),
                                )
                                .unwrap();
                            }
                            let result = match operation {
                                "get" => cache.get(exec, &identities[2]).map(|_| ()),
                                "insert" => cache
                                    .mark_resolving(
                                        exec,
                                        identities[3].try_clone().unwrap(),
                                        insertion_reservation.take().unwrap(),
                                    )
                                    .map(|_| ()),
                                "available" => cache
                                    .store_available(
                                        exec,
                                        &identities[2],
                                        available_snapshot.take().unwrap(),
                                        None,
                                    )
                                    .map(|_| ()),
                                "failed" => cache
                                    .store_failed(
                                        exec,
                                        &identities[2],
                                        missing_dependency_cause(),
                                        None,
                                    )
                                    .map(|_| ()),
                                "remove" => {
                                    cache.remove_resolving(exec, &identities[2]).map(|_| ())
                                }
                                _ => unreachable!(),
                            };
                            if cancel {
                                assert!(matches!(
                                    result,
                                    Err(ScopeAbortCause::Control(ControlCause::Cancelled { .. }))
                                ));
                            } else {
                                assert!(
                                    matches!(result, Err(ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                            dimension: ImportDimension::WorkUnits,
                            class: CounterClass::Consumed,
                            value,
                            limit,
                        })) if value == before.consumed() + completed + 1 && limit == before.consumed() + completed)
                                );
                            }
                            let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
                            let charged = completed + u64::from(!cancel);
                            assert_eq!(
                                work.attempted() - before.attempted(),
                                charged,
                                "{operation}"
                            );
                            assert_eq!(work.consumed() - before.consumed(), charged, "{operation}");
                            assert_eq!(cache.index.slots, original_slots);
                            assert_eq!(cache.entries.len(), 3);
                            assert_eq!(cache.entry_count, 3);
                            assert_eq!(cache.free_entry, None);
                            assert_eq!(cache.index.tombstones, 0);
                            for (index, identity) in identities[..3].iter().enumerate() {
                                let Some(DependencyCacheRecordSlot::Occupied(record)) =
                                    cache.entries.get(index)
                                else {
                                    panic!("a rejected operation must not remove a record")
                                };
                                assert_eq!(&record.identity, identity);
                                assert!(matches!(record.entry, DependencyCacheEntry::Resolving));
                            }
                            assert_eq!(live_scratch_bytes(exec), baseline);
                            drop(cache);
                        },
                    );
                }
            }
        }
    }

    #[test]
    fn cache_growth_and_tombstone_rebuild_quota_failures_preserve_live_storage() {
        for tombstones in [false, true] {
            let authority = AuthorityDomain::new();
            let hash_builder = RandomState::new();
            let mut succeeded = false;
            let mut failures = 0;
            for quota in 0..=128_u64 {
                with_store_body(ImportOperationControl::default(), |exec| {
                    let (mut cache, identities) =
                        cache_with_records(exec, 4, &authority, &hash_builder);
                    if tombstones {
                        assert!(cache.remove_resolving(exec, &identities[1]).unwrap());
                        assert!(cache.remove_resolving(exec, &identities[2]).unwrap());
                    }
                    let original_slots = cache.index.slots.clone();
                    let original_entries = cache.entries.as_ptr();
                    let original_shape = (
                        cache.entries.len(),
                        cache.entries.capacity(),
                        cache.entry_count,
                        cache.free_entry,
                        cache.index.tombstones,
                    );
                    let plan = cache.capacity_plan().unwrap();
                    assert_eq!(
                        plan.index_replacement.unwrap().slots,
                        if tombstones { 8 } else { 16 }
                    );
                    assert_eq!(plan.entry_replacement.is_some(), !tombstones);
                    let entry_candidate = reserve_scratch(
                        exec,
                        plan.temporary_envelope_bytes(DependencyCacheStorage::Entries),
                    );
                    let index_candidate = reserve_scratch(
                        exec,
                        plan.temporary_envelope_bytes(DependencyCacheStorage::Index),
                    );
                    let before = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
                    exec.tighten_dimension_policy(
                        ImportDimension::WorkUnits,
                        DimensionPolicy::counter(u64::MAX, before.consumed() + quota),
                    )
                    .unwrap();
                    match cache.apply_capacity_plan(exec, plan) {
                        Err(DependencyCacheCapacityError::Work(ScopeAbortCause::Ledger(
                            LedgerCause::LimitExceeded {
                                dimension: ImportDimension::WorkUnits,
                                class: CounterClass::Consumed,
                                value,
                                limit,
                            },
                        ))) => {
                            assert!(value > limit);
                            assert_eq!(limit, before.consumed() + quota);
                            assert_eq!(cache.index.slots, original_slots);
                            assert_eq!(cache.entries.as_ptr(), original_entries);
                            assert_eq!(
                                (
                                    cache.entries.len(),
                                    cache.entries.capacity(),
                                    cache.entry_count,
                                    cache.free_entry,
                                    cache.index.tombstones
                                ),
                                original_shape
                            );
                            plan.verify(&cache).unwrap();
                            failures += 1;
                        }
                        Ok(actual) => {
                            // Reconcile candidate reservations just as the caller must after commit.
                            for (storage, mut reservation) in [
                                (DependencyCacheStorage::Entries, entry_candidate),
                                (DependencyCacheStorage::Index, index_candidate),
                            ] {
                                if let Some(bytes) = actual.retained_bytes(storage) {
                                    exec.resize(&mut reservation, bytes).unwrap();
                                    cache.retain_capacity_reservation(storage, Some(reservation));
                                }
                            }
                            assert_eq!(cache.index.tombstones, 0);
                            assert_eq!(cache.entry_count, if tombstones { 2 } else { 4 });
                            succeeded = true;
                            assert_eq!(cache.available_identity(0), Some(&identities[0]));
                            drop(cache);
                            return;
                        }
                        Err(cause) => panic!("unexpected capacity error: {cause:?}"),
                    }
                    assert_eq!(cache.available_identity(0), Some(&identities[0]));
                    drop(entry_candidate);
                    drop(index_candidate);
                    drop(cache);
                });
                if succeeded {
                    break;
                }
            }
            assert!(succeeded, "the real quota sweep must reach success");
            assert!(
                failures > 8,
                "the sweep must continue through late rebuild work"
            );
        }
    }

    #[test]
    fn cache_rebuild_cancellation_preserves_live_storage_through_the_commit_poll() {
        let authority = AuthorityDomain::new();
        let hash_builder = RandomState::new();
        let mut reached_commit = false;
        for cancel_after in 1..=64 {
            let calls = Arc::new(AtomicUsize::new(0));
            let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
            with_store_body(
                ImportOperationControl::default().with_cancellation(CancelOnPoll {
                    calls: Arc::clone(&calls),
                    cancel_at: Arc::clone(&cancel_at),
                }),
                |exec| {
                    let (mut cache, identities) =
                        cache_with_records(exec, 4, &authority, &hash_builder);
                    let original_slots = cache.index.slots.clone();
                    let original_entries = cache.entries.as_ptr();
                    let plan = cache.capacity_plan().unwrap();
                    let entry_candidate = reserve_scratch(
                        exec,
                        plan.temporary_envelope_bytes(DependencyCacheStorage::Entries),
                    );
                    let index_candidate = reserve_scratch(
                        exec,
                        plan.temporary_envelope_bytes(DependencyCacheStorage::Index),
                    );
                    let before = calls.load(Ordering::Acquire);
                    cancel_at.store(before + cancel_after, Ordering::Release);
                    match cache.apply_capacity_plan(exec, plan) {
                        Err(DependencyCacheCapacityError::Work(ScopeAbortCause::Control(
                            ControlCause::Cancelled { .. },
                        ))) => {
                            assert_eq!(calls.load(Ordering::Acquire) - before, cancel_after);
                            assert_eq!(cache.index.slots, original_slots);
                            assert_eq!(cache.entries.as_ptr(), original_entries);
                            plan.verify(&cache).unwrap();
                            assert_eq!(cache.available_identity(0), Some(&identities[0]));
                        }
                        Ok(actual) => {
                            for (storage, mut reservation) in [
                                (DependencyCacheStorage::Entries, entry_candidate),
                                (DependencyCacheStorage::Index, index_candidate),
                            ] {
                                if let Some(bytes) = actual.retained_bytes(storage) {
                                    exec.resize(&mut reservation, bytes).unwrap();
                                    cache.retain_capacity_reservation(storage, Some(reservation));
                                }
                            }
                            reached_commit = true;
                            drop(cache);
                            return;
                        }
                        Err(cause) => panic!("unexpected capacity error: {cause:?}"),
                    }
                    drop(entry_candidate);
                    drop(index_candidate);
                    drop(cache);
                },
            );
            if reached_commit {
                break;
            }
        }
        assert!(
            reached_commit,
            "cancellation sweep must eventually pass the final commit poll"
        );
    }

    #[test]
    fn cache_candidate_initialization_admits_only_one_bounded_chunk_at_a_time() {
        with_store_body(ImportOperationControl::default(), |exec| {
            let (mut cache, identities) =
                cache_with_records(exec, 128, &AuthorityDomain::new(), &RandomState::new());
            let original_slots = cache.index.slots.clone();
            let plan = cache.capacity_plan().unwrap();
            assert_eq!(plan.index_replacement.unwrap().slots, 512);
            let entry_candidate = reserve_scratch(
                exec,
                plan.temporary_envelope_bytes(DependencyCacheStorage::Entries),
            );
            let index_candidate = reserve_scratch(
                exec,
                plan.temporary_envelope_bytes(DependencyCacheStorage::Index),
            );
            let before = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
            exec.tighten_dimension_policy(
                ImportDimension::WorkUnits,
                DimensionPolicy::counter(u64::MAX, before.consumed() + 256),
            )
            .unwrap();
            assert!(
                matches!(cache.apply_capacity_plan(exec, plan), Err(DependencyCacheCapacityError::Work(ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
            dimension: ImportDimension::WorkUnits,
            class: CounterClass::Consumed,
            value,
            limit,
        }))) if value == before.consumed() + 512 && limit == before.consumed() + 256)
            );
            assert_eq!(cache.index.slots, original_slots);
            plan.verify(&cache).unwrap();
            assert_eq!(cache.available_identity(0), Some(&identities[0]));
            drop(entry_candidate);
            drop(index_candidate);
            drop(cache);
        });
    }

    #[test]
    fn failure_context_redacts_rejected_utf8_and_keeps_owned_storage_admitted() {
        with_store_body(ImportOperationControl::default(), |exec| {
            let baseline = live_scratch_bytes(exec);
            let authority = AuthorityDomain::new();
            let source = AssetPath::new("models/materials/library.side").unwrap();
            let role = DependencyRoleId::new("payload.required").unwrap();
            let reference = "界".repeat(AssetPath::MAX_BYTES);
            let (context, reservation) = DependencyFailureContext::try_capture(
                exec,
                Some(&authority),
                &source,
                &role,
                &reference,
                None,
                None,
            )
            .unwrap();
            assert_eq!(context.origin().path(), &source);
            assert_eq!(context.origin().authority(), Some(&authority));
            assert_eq!(context.role(), &role);
            assert_eq!(context.requested_reference_bytes(), reference.len());
            assert!(!context.requested_reference_is_truncated());
            assert!(context.requested_reference_is_redacted());
            assert_eq!(context.requested_reference(), None);
            assert_eq!(live_scratch_bytes(exec), baseline + reservation.bytes());
            assert!(!format!("{context:?}").contains(&reference));
            drop(context);
            drop(reservation);
            assert_eq!(live_scratch_bytes(exec), baseline);
        });
    }

    #[test]
    fn dependency_role_id_has_one_canonical_grammar() {
        assert_eq!(
            DependencyRoleId::new("material.library")
                .expect("valid role")
                .as_str(),
            "material.library"
        );
        for invalid in [
            "",
            "Material",
            ".material",
            "material.",
            "material..image",
            "-image",
            "image-",
            "material-.image",
            "material.-image",
            "图像",
        ] {
            assert!(
                DependencyRoleId::new(invalid).is_err(),
                "accepted {invalid:?}"
            );
        }
    }

    #[test]
    fn shared_snapshot_allocation_counts_the_complete_arc_payload() {
        let expected = size_of::<SharedDependencySnapshot>()
            .checked_add(size_of::<usize>() * 4)
            .expect("shared snapshot fixture size");
        let actual = shared_dependency_snapshot_allocation_bytes()
            .expect("shared snapshot allocation must fit usize");

        assert_eq!(actual, expected);
        assert!(actual > size_of::<Vec<u8>>() + size_of::<usize>() * 4);
    }

    #[test]
    fn dependency_role_id_is_fixed_capacity_and_clone_is_allocation_free() {
        const STATIC: DependencyRoleId = DependencyRoleId::from_static("material.library");
        const HYPHENS: DependencyRoleId = DependencyRoleId::from_static("material--image");
        let role = DependencyRoleId::new("material.library").unwrap();
        let cloned = role.clone();

        assert_eq!(size_of::<DependencyRoleId>(), MAX_DEPENDENCY_ROLE_ID_BYTES);
        assert_eq!(cloned, role);
        assert_eq!(STATIC, role);
        assert_eq!(HYPHENS.as_str(), "material--image");
    }

    #[test]
    fn dependency_cache_capacity_distinguishes_entry_and_index_ledger_evidence() {
        let mut cache = DependencyCache::new();
        assert!(cache.index.hash_builder.is_none());
        let plan = cache.capacity_plan().unwrap();
        let entry_envelope = plan.temporary_envelope_bytes(DependencyCacheStorage::Entries);
        let index_envelope = plan.temporary_envelope_bytes(DependencyCacheStorage::Index);
        assert!(entry_envelope > 0);
        assert!(index_envelope > 0);

        with_store_body(ImportOperationControl::default(), |exec| {
            let baseline = live_scratch_bytes(exec);
            let mut entry_reservation = reserve_scratch(exec, entry_envelope);
            let mut index_reservation = reserve_scratch(exec, index_envelope);

            let actual = cache.apply_capacity_plan(exec, plan).unwrap();
            assert!(cache.index.hash_builder.is_some());
            let entry_bytes = actual
                .retained_bytes(DependencyCacheStorage::Entries)
                .unwrap();
            let index_bytes = actual
                .retained_bytes(DependencyCacheStorage::Index)
                .unwrap();
            exec.resize(&mut entry_reservation, entry_bytes).unwrap();
            exec.resize(&mut index_reservation, index_bytes).unwrap();
            assert_eq!(
                entry_bytes,
                u64::try_from(
                    cache
                        .entries
                        .capacity()
                        .checked_mul(size_of::<DependencyCacheRecordSlot>())
                        .unwrap()
                )
                .unwrap()
            );
            assert_eq!(
                index_bytes,
                u64::try_from(
                    cache
                        .index
                        .slots
                        .capacity()
                        .checked_mul(size_of::<usize>())
                        .unwrap()
                )
                .unwrap()
            );
            cache.retain_capacity_reservation(
                DependencyCacheStorage::Entries,
                Some(entry_reservation),
            );
            cache.retain_capacity_reservation(
                DependencyCacheStorage::Index,
                Some(index_reservation),
            );

            assert_eq!(
                live_scratch_bytes(exec),
                baseline
                    .checked_add(entry_bytes)
                    .and_then(|bytes| bytes.checked_add(index_bytes))
                    .unwrap()
            );
            drop(cache);
            assert_eq!(live_scratch_bytes(exec), baseline);
        });
    }

    #[test]
    fn dependency_index_high_cardinality_lookups_use_bounded_probe_work() {
        const ENTRY_COUNT: usize = 4_096;
        let authority = AuthorityDomain::new();
        let mut identities = Vec::with_capacity(ENTRY_COUNT);
        let mut index = DependencyIndex::new();
        index.install(vec![DEPENDENCY_INDEX_EMPTY; ENTRY_COUNT * 2]);
        let mut insertion_probes = 0_usize;

        for record_index in 0..ENTRY_COUNT {
            let identity = indexed_identity(&authority, "high-cardinality", record_index);
            let probe = index.probe(&identity, |candidate| {
                identities
                    .get(candidate)
                    .is_some_and(|stored| stored == &identity)
            });
            insertion_probes = insertion_probes.checked_add(probe._probes).unwrap();
            assert!(probe.record_index.is_none());
            index.occupy(probe.insertion_slot.unwrap(), record_index);
            identities.push(identity);
        }

        let mut lookup_probes = 0_usize;
        for (record_index, identity) in identities.iter().enumerate() {
            let probe = index.probe(identity, |candidate| {
                identities
                    .get(candidate)
                    .is_some_and(|stored| stored == identity)
            });
            lookup_probes = lookup_probes.checked_add(probe._probes).unwrap();
            assert_eq!(probe.record_index, Some(record_index));
        }

        let linear_scan_probes = ENTRY_COUNT.checked_mul(ENTRY_COUNT).unwrap();
        assert!(insertion_probes < ENTRY_COUNT * 16);
        assert!(lookup_probes < ENTRY_COUNT * 16);
        assert!(lookup_probes < linear_scan_probes / 128);
    }

    #[test]
    fn dependency_index_budget_rejection_stops_before_the_next_candidate_comparison() {
        let identity = indexed_identity(&AuthorityDomain::new(), "budget", 0);
        let hash_builder = RandomState::new();
        let mut slots = [DEPENDENCY_INDEX_EMPTY; 8];
        let mask = slots.len() - 1;
        let first = hash_builder.hash_one(&identity) as usize & mask;
        // Three occupied slots force a known collision chain regardless of the random seed.
        for offset in 0..3 {
            slots[(first + offset) & mask] = offset;
        }

        for completed in [0_u64, 1, 2] {
            with_store_body(ImportOperationControl::default(), |exec| {
                exec.tighten_dimension_policy(
                    ImportDimension::WorkUnits,
                    baozi_operation::DimensionPolicy::counter(u64::MAX, completed),
                )
                .unwrap();
                let mut comparisons = 0_u64;
                let result = DependencyIndex::try_probe_slots(
                    &slots,
                    &hash_builder,
                    &identity,
                    |_| {
                        comparisons += 1;
                        false
                    },
                    || {
                        exec.charge_attempted(ImportDimension::WorkUnits, 1)
                            .map_err(|cause| cause.into_scope_abort_cause())?;
                        exec.charge_consumed(ImportDimension::WorkUnits, 1)
                            .map_err(|cause| cause.into_scope_abort_cause())
                    },
                );
                assert!(matches!(
                    result,
                    Err(ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                        dimension: ImportDimension::WorkUnits,
                        class: baozi_operation::CounterClass::Consumed,
                        value,
                        limit,
                    })) if value == completed + 1 && limit == completed
                ));
                assert_eq!(comparisons, completed);
                let work = exec.dimension_state(ImportDimension::WorkUnits).unwrap();
                assert_eq!(work.attempted(), completed + 1);
                // The ledger retains the failing consumed charge before reporting its limit;
                // before_probe still rejects it before the next slot or candidate is read.
                assert_eq!(work.consumed(), completed + 1);
            });
        }
    }

    #[test]
    fn dependency_index_tombstones_preserve_record_indices_and_are_reused() {
        const ENTRY_COUNT: usize = 64;
        let authority = AuthorityDomain::new();
        let identities = (0..ENTRY_COUNT)
            .map(|record_index| indexed_identity(&authority, "stable", record_index))
            .collect::<Vec<_>>();
        let mut index = DependencyIndex::new();
        index.install(vec![DEPENDENCY_INDEX_EMPTY; ENTRY_COUNT * 4]);
        for (record_index, identity) in identities.iter().enumerate() {
            let probe = index.probe(identity, |candidate| {
                identities
                    .get(candidate)
                    .is_some_and(|stored| stored == identity)
            });
            index.occupy(probe.insertion_slot.unwrap(), record_index);
        }

        let removed_record = ENTRY_COUNT / 2;
        let removed_probe = index.probe(&identities[removed_record], |candidate| {
            identities
                .get(candidate)
                .is_some_and(|stored| stored == &identities[removed_record])
        });
        let removed_slot = removed_probe.matched_slot.unwrap();
        index.remove(removed_slot);
        assert_eq!(index.tombstones, 1);

        for (record_index, identity) in identities.iter().enumerate() {
            if record_index == removed_record {
                continue;
            }
            let probe = index.probe(identity, |candidate| {
                identities
                    .get(candidate)
                    .is_some_and(|stored| stored == identity)
            });
            assert_eq!(probe.record_index, Some(record_index));
        }

        let replacement = (0..100_000)
            .map(|candidate| indexed_identity(&authority, "replacement", candidate))
            .find(|identity| {
                index
                    .probe(identity, |candidate| {
                        identities
                            .get(candidate)
                            .is_some_and(|stored| stored == identity)
                    })
                    .insertion_slot
                    == Some(removed_slot)
            })
            .expect("a bounded search must find an identity whose probe reuses the tombstone");
        let replacement_probe = index.probe(&replacement, |candidate| {
            identities
                .get(candidate)
                .is_some_and(|stored| stored == &replacement)
        });
        index.occupy(replacement_probe.insertion_slot.unwrap(), ENTRY_COUNT);
        assert_eq!(index.tombstones, 0);
    }

    #[test]
    fn dependency_cache_reuses_vacant_resolving_records_without_moving_live_indices() {
        with_store_body(ImportOperationControl::default(), |exec| {
            let authority = AuthorityDomain::new();
            let identities = (0..3)
                .map(|record_index| indexed_identity(&authority, "record", record_index))
                .collect::<Vec<_>>();
            let mut cache = DependencyCache::new();

            for identity in &identities {
                prepare_cache_capacity(exec, &mut cache);
                let reservation = reserve_scratch(exec, 1);
                assert!(
                    cache
                        .mark_resolving(exec, identity.try_clone().unwrap(), reservation)
                        .unwrap()
                );
            }
            assert_eq!(
                cache
                    .get(exec, &identities[0])
                    .unwrap()
                    .map(|(index, _)| index),
                Some(0)
            );
            assert_eq!(
                cache
                    .get(exec, &identities[1])
                    .unwrap()
                    .map(|(index, _)| index),
                Some(1)
            );
            assert_eq!(
                cache
                    .get(exec, &identities[2])
                    .unwrap()
                    .map(|(index, _)| index),
                Some(2)
            );

            assert!(cache.remove_resolving(exec, &identities[1]).unwrap());
            assert!(cache.get(exec, &identities[1]).unwrap().is_none());
            assert_eq!(
                cache
                    .get(exec, &identities[0])
                    .unwrap()
                    .map(|(index, _)| index),
                Some(0)
            );
            assert_eq!(
                cache
                    .get(exec, &identities[2])
                    .unwrap()
                    .map(|(index, _)| index),
                Some(2)
            );

            let replacement = indexed_identity(&authority, "record-replacement", 0);
            prepare_cache_capacity(exec, &mut cache);
            let replacement_reservation = reserve_scratch(exec, 1);
            assert!(
                cache
                    .mark_resolving(
                        exec,
                        replacement.try_clone().unwrap(),
                        replacement_reservation,
                    )
                    .unwrap()
            );
            assert_eq!(
                cache
                    .get(exec, &replacement)
                    .unwrap()
                    .map(|(index, _)| index),
                Some(1)
            );
            assert_eq!(
                cache
                    .get(exec, &identities[2])
                    .unwrap()
                    .map(|(index, _)| index),
                Some(2)
            );
        });
    }

    #[test]
    fn dependency_cache_never_reuses_an_available_origin_node() {
        with_store_body(ImportOperationControl::default(), |exec| {
            let authority = AuthorityDomain::new();
            let identity = indexed_identity(&authority, "available", 0);
            let mut cache = DependencyCache::new();
            prepare_cache_capacity(exec, &mut cache);

            let reservation = reserve_scratch(exec, 1);
            assert!(
                cache
                    .mark_resolving(exec, identity.try_clone().unwrap(), reservation,)
                    .unwrap()
            );
            let bytes = Arc::new(SharedDependencySnapshot::new(
                AssetSnapshot::Metered(AccountedVec::new()),
                reserve_scratch(exec, 1),
            ));
            assert_eq!(
                cache.store_available(exec, &identity, bytes, None).unwrap(),
                Some(0)
            );

            assert!(!cache.remove_resolving(exec, &identity).unwrap());
            assert_eq!(cache.available_identity(0), Some(&identity));
        });
    }

    #[test]
    fn dependency_failure_cache_preserves_the_first_session_failure() {
        with_store_body(ImportOperationControl::default(), |exec| {
            let authority = AuthorityDomain::new();
            let identity = indexed_identity(&authority, "missing", 0);
            let mut cache = DependencyCache::new();
            prepare_cache_capacity(exec, &mut cache);
            let reservation = reserve_scratch(exec, 1);
            assert!(
                cache
                    .mark_resolving(exec, identity.try_clone().unwrap(), reservation,)
                    .unwrap()
            );
            let cache_index = cache
                .store_failed(
                    exec,
                    &identity,
                    ScopeAbortCause::AssetOpen(AssetOpenError::new(
                        AssetOpenStage::Open,
                        AssetOpenErrorKind::NotFound,
                    )),
                    None,
                )
                .expect("the resolving cache entry must accept its first failure");

            for _ in 0..2 {
                let cached = cache
                    .failed(cache_index)
                    .expect("replaying a failure must not consume the cache entry");
                assert_eq!(
                    cached.unavailable(),
                    CachedDependencyUnavailable::EnvironmentDependent {
                        code: CachedDependencyIoCode::Missing,
                    }
                );
                assert!(matches!(
                    cached.cloned_scope_cause(),
                    ScopeAbortCause::AssetOpen(error)
                        if error.stage() == AssetOpenStage::Open
                            && error.kind() == AssetOpenErrorKind::NotFound
                ));
            }
            assert!(matches!(
                cache.get(exec, &identity).unwrap(),
                Some((index, DependencyCacheEntry::Failed(_))) if index == cache_index
            ));

            assert!(
                cache
                    .store_failed(exec, &identity, missing_dependency_cause(), None)
                    .is_err()
            );
            assert!(matches!(
                cache.failed(cache_index).unwrap().cause(),
                ScopeAbortCause::AssetOpen(_)
            ));
        });
    }

    #[test]
    fn trusted_reader_contract_failure_cannot_enter_dependency_cache() {
        let cause = ScopeAbortCause::AssetRead(AssetReadError::contract_violation(
            AssetReadContractViolation::CountExceedsBuffer {
                returned: 2,
                capacity: 1,
            },
        ));

        assert!(matches!(
            CachedDependencyFailure::try_new(
                cause,
                None,
            ),
            Err(ScopeAbortCause::AssetRead(error))
                if matches!(
                    error.kind(),
                    AssetReadErrorKind::ContractViolation(
                        AssetReadContractViolation::CountExceedsBuffer {
                            returned: 2,
                            capacity: 1,
                        }
                    )
                )
        ));
    }

    #[test]
    fn dependency_origin_remains_session_bound_after_snapshot_drop() {
        with_store_body(ImportOperationControl::default(), |exec| {
            let issuer = DependencyOriginIssuer::new();
            let io = MemoryAssetIo::new();
            let authority = io.authority_domain();
            let identity = indexed_identity(&authority, "origin", 0);
            let mut cache = DependencyCache::new();
            prepare_cache_capacity(exec, &mut cache);
            let reservation = reserve_scratch(exec, 1);
            assert!(
                cache
                    .mark_resolving(exec, identity.try_clone().unwrap(), reservation,)
                    .unwrap()
            );
            let bytes = Arc::new(SharedDependencySnapshot::new(
                AssetSnapshot::Metered(AccountedVec::new()),
                reserve_scratch(exec, 1),
            ));
            let origin_node = cache
                .store_available(exec, &identity, Arc::clone(&bytes), None)
                .unwrap()
                .expect("the resolving dependency must become available");
            let snapshot = DependencySnapshot::new(
                &issuer,
                &io,
                origin_node,
                DependencySnapshotIdentity::new(identity, None, reserve_scratch(exec, 1)),
                bytes,
                DependencyCacheDisposition::Fresh,
            );

            let origin = snapshot.origin();
            drop(snapshot);

            assert!(size_of::<DependencyOriginIssuer>() > 0);
            assert!(origin.is_issued_by(&issuer));
            let DependencyOriginNode::Dependency {
                index,
                io: origin_io,
            } = origin.node()
            else {
                panic!("a dependency snapshot retains its declaring origin");
            };
            assert_eq!(index, origin_node);
            assert!(std::ptr::eq(origin_io, &io));
            assert!(cache.available_identity(origin_node).is_some());
        });
    }
}
