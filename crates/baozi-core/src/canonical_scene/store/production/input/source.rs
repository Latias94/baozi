use crate::FormatId;
use crate::provenance::{
    ContentDigest, ResourceIdentity, ResourceIdentityError, SourceDisplayName, SourceObjectLocator,
    validate_resource_identity,
};

use super::NodeLocalId;

/// How a resource received its session-local Scene label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionOpaqueReason {
    CallerLabel,
    Generated,
    UnregisteredResolver,
    SessionFallback,
}

/// Identity of an observed resource within one profile authoring batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceIdentityLocalId(u32);

impl ResourceIdentityLocalId {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub(in crate::canonical_scene::store) const fn index(self) -> u32 {
        self.0
    }
}

/// One observed resource with its session-local label and optional snapshot bytes.
#[derive(Debug, Clone, Copy)]
pub struct ObservedResourceAuthoring<'input> {
    identity: &'input str,
    opaque_reason: SessionOpaqueReason,
    snapshot_bytes: Option<&'input [u8]>,
}

impl<'input> ObservedResourceAuthoring<'input> {
    pub const fn session_opaque(
        identity: &'input ResourceIdentity,
        reason: SessionOpaqueReason,
    ) -> Self {
        Self::from_session_label(identity.as_str(), reason)
    }

    /// Validates and borrows a session-local logical label.
    pub fn try_session_opaque_label(
        identity: &'input str,
        reason: SessionOpaqueReason,
    ) -> Result<Self, ResourceIdentityError> {
        validate_resource_identity(identity)?;
        Ok(Self::from_session_label(identity, reason))
    }

    const fn from_session_label(identity: &'input str, reason: SessionOpaqueReason) -> Self {
        Self {
            identity,
            opaque_reason: reason,
            snapshot_bytes: None,
        }
    }

    /// Attaches transient bytes for images that reference this resource.
    ///
    /// An empty slice is a present snapshot.
    pub const fn with_snapshot_bytes(mut self, bytes: &'input [u8]) -> Self {
        self.snapshot_bytes = Some(bytes);
        self
    }

    pub const fn identity(self) -> &'input str {
        self.identity
    }

    pub(in crate::canonical_scene::store) const fn snapshot_bytes(self) -> Option<&'input [u8]> {
        self.snapshot_bytes
    }

    pub(in crate::canonical_scene::store) const fn opaque_reason(self) -> SessionOpaqueReason {
        self.opaque_reason
    }
}

/// Identity of a source object within one profile authoring batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceIdentityLocalId(u32);

impl SourceIdentityLocalId {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub(in crate::canonical_scene::store) const fn index(self) -> u32 {
        self.0
    }
}

/// One source object identity before references are compiled to retained rows.
#[derive(Debug, Clone, Copy)]
pub struct SourceIdentityAuthoring<'input> {
    resource: ResourceIdentityLocalId,
    format: &'input FormatId,
    locator: &'input SourceObjectLocator,
    display_name: Option<&'input SourceDisplayName>,
    content_digest: Option<ContentDigest>,
}

impl<'input> SourceIdentityAuthoring<'input> {
    pub const fn new(
        resource: ResourceIdentityLocalId,
        format: &'input FormatId,
        locator: &'input SourceObjectLocator,
    ) -> Self {
        Self {
            resource,
            format,
            locator,
            display_name: None,
            content_digest: None,
        }
    }

    pub const fn with_display_name(mut self, display_name: &'input SourceDisplayName) -> Self {
        self.display_name = Some(display_name);
        self
    }

    pub const fn with_content_digest(mut self, content_digest: ContentDigest) -> Self {
        self.content_digest = Some(content_digest);
        self
    }

    pub const fn resource(self) -> ResourceIdentityLocalId {
        self.resource
    }

    pub const fn format(self) -> &'input FormatId {
        self.format
    }

    pub const fn locator(self) -> &'input SourceObjectLocator {
        self.locator
    }

    pub(in crate::canonical_scene::store) const fn display_name(
        self,
    ) -> Option<&'input SourceDisplayName> {
        self.display_name
    }

    pub(in crate::canonical_scene::store) const fn content_digest(self) -> Option<ContentDigest> {
        self.content_digest
    }
}

/// An address for descriptive metadata or a direct source declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProfileOwner {
    Scene,
    SyntheticRoot,
    Node(NodeLocalId),
    Camera(u32),
    Light(u32),
    Image(u32),
    Sampler(u32),
    Texture(u32),
    TextureBinding(u32),
    Material(u32),
    LogicalMesh(u32),
    Primitive(u32),
    /// An attribute in an input primitive row, addressed within that primitive.
    Attribute {
        primitive: u32,
        local: u32,
    },
    MeshInstance(u32),
    Skin(u32),
    MorphDefinition(u32),
    MorphDelta(u32),
    AnimationClip(u32),
    AnimationChannel(u32),
}

/// One optional direct source declaration for a canonical owner.
#[derive(Debug, Clone, Copy)]
pub struct SourceOriginAuthoring {
    owner: ProfileOwner,
    source: SourceIdentityLocalId,
}

impl SourceOriginAuthoring {
    pub const fn new(owner: ProfileOwner, source: SourceIdentityLocalId) -> Self {
        Self { owner, source }
    }

    pub const fn owner(self) -> ProfileOwner {
        self.owner
    }

    pub const fn source(self) -> SourceIdentityLocalId {
        self.source
    }
}
