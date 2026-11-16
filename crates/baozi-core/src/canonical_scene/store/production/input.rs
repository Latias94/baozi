use std::convert::Infallible;

use crate::entity::AuthoredTransform;

pub(in crate::canonical_scene::store) mod animation;
pub(in crate::canonical_scene::store) mod appearance;
pub(in crate::canonical_scene::store) mod deformation;
pub(in crate::canonical_scene::store) mod geometry;
pub(in crate::canonical_scene::store) mod metadata;
pub(in crate::canonical_scene::store) mod source;
pub(in crate::canonical_scene::store) mod spatial;

/// Distinguishes an absent source field from a present value, including an empty slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Presence<T> {
    Absent,
    Present(T),
}

impl<T> Presence<T> {
    pub const fn as_ref(&self) -> Presence<&T> {
        match self {
            Self::Absent => Presence::Absent,
            Self::Present(value) => Presence::Present(value),
        }
    }
}

/// Identity of an authored node within one producer batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeLocalId(u32);

impl NodeLocalId {
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    pub const fn index(self) -> u32 {
        self.0
    }
}

impl From<u32> for NodeLocalId {
    fn from(index: u32) -> Self {
        Self::new(index)
    }
}

/// Ordered parent relation for one authored non-root node.
///
/// `child_ordinal` is the zero-based position in the parent's source child list.
/// Coupling it to the parent identity keeps ordered-child semantics local instead
/// of requiring a producer to choose a traversal order. Final public indices retain local order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeParent {
    node: NodeLocalId,
    child_ordinal: u32,
}

impl NodeParent {
    pub const fn new(node: NodeLocalId, child_ordinal: u32) -> Self {
        Self {
            node,
            child_ordinal,
        }
    }

    pub const fn node(self) -> NodeLocalId {
        self.node
    }

    pub const fn child_ordinal(self) -> u32 {
        self.child_ordinal
    }
}

/// One authored node whose local index becomes its final public node index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeAuthoringNode<'a> {
    name: Presence<&'a str>,
    parent: Presence<NodeParent>,
    authored_transform: AuthoredTransform,
    camera: Presence<spatial::CameraLocalId>,
    light: Presence<spatial::LightLocalId>,
}

impl<'a> NodeAuthoringNode<'a> {
    pub const fn new(
        parent: Presence<NodeParent>,
        authored_transform: AuthoredTransform,
        camera: Presence<spatial::CameraLocalId>,
        light: Presence<spatial::LightLocalId>,
    ) -> Self {
        Self {
            name: Presence::Absent,
            parent,
            authored_transform,
            camera,
            light,
        }
    }

    pub const fn with_name(mut self, name: &'a str) -> Self {
        self.name = Presence::Present(name);
        self
    }

    pub const fn name(self) -> Presence<&'a str> {
        self.name
    }

    pub const fn parent(self) -> Presence<NodeParent> {
        self.parent
    }

    pub const fn authored_transform(self) -> AuthoredTransform {
        self.authored_transform
    }

    pub const fn camera(self) -> Presence<spatial::CameraLocalId> {
        self.camera
    }

    pub const fn light(self) -> Presence<spatial::LightLocalId> {
        self.light
    }
}

/// Borrowed node-domain input supplied by a format producer.
///
/// `roots` is explicit because an absent source field and a present empty root list
/// carry different source semantics. Root slice order defines the synthetic root's
/// ordered children; each non-root node carries its source child ordinal. Local node
/// identifiers index `nodes`.
#[derive(Debug, Clone, Copy)]
pub struct NodeAuthoringBatch<'a> {
    roots: Presence<&'a [NodeLocalId]>,
    nodes: &'a [NodeAuthoringNode<'a>],
}

/// Real source identities, optional direct origins, descriptive metadata and resource snapshots.
#[derive(Debug, Clone, Copy)]
pub struct ProfileAuthoringBatch<'a> {
    resources: &'a [source::ObservedResourceAuthoring<'a>],
    source_identities: &'a [source::SourceIdentityAuthoring<'a>],
    source_origins: &'a [source::SourceOriginAuthoring],
    metadata: metadata::MetadataAuthoringBatch<'a>,
    resource_snapshots: &'a [ResourceSnapshotAuthoring<'a>],
}

impl<'a> ProfileAuthoringBatch<'a> {
    pub const fn empty() -> Self {
        Self::new(&[], &[], metadata::MetadataAuthoringBatch::empty())
    }

    pub const fn new(
        resources: &'a [source::ObservedResourceAuthoring<'a>],
        source_identities: &'a [source::SourceIdentityAuthoring<'a>],
        metadata: metadata::MetadataAuthoringBatch<'a>,
    ) -> Self {
        Self {
            resources,
            source_identities,
            source_origins: &[],
            metadata,
            resource_snapshots: &[],
        }
    }

    pub const fn with_source_origins(
        mut self,
        origins: &'a [source::SourceOriginAuthoring],
    ) -> Self {
        self.source_origins = origins;
        self
    }

    pub const fn with_metadata(mut self, metadata: metadata::MetadataAuthoringBatch<'a>) -> Self {
        self.metadata = metadata;
        self
    }

    /// Injects transient session bytes for same-session image resolution.
    pub const fn with_resource_snapshots(
        mut self,
        snapshots: &'a [ResourceSnapshotAuthoring<'a>],
    ) -> Self {
        self.resource_snapshots = snapshots;
        self
    }

    pub const fn resources(self) -> &'a [source::ObservedResourceAuthoring<'a>] {
        self.resources
    }
    pub const fn source_identities(self) -> &'a [source::SourceIdentityAuthoring<'a>] {
        self.source_identities
    }
    pub const fn source_origins(self) -> &'a [source::SourceOriginAuthoring] {
        self.source_origins
    }
    pub const fn metadata(self) -> metadata::MetadataAuthoringBatch<'a> {
        self.metadata
    }
    pub const fn snapshots(self) -> &'a [ResourceSnapshotAuthoring<'a>] {
        self.resource_snapshots
    }

    pub(in crate::canonical_scene::store) const fn resource_snapshots(
        self,
    ) -> ResourceSnapshotAuthoringTable<'a> {
        ResourceSnapshotAuthoringTable::new(self.resources.len(), self.resource_snapshots)
    }
}

/// One transient session-owned byte snapshot aligned with a profile resource identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceSnapshotAuthoring<'a> {
    bytes: Presence<&'a [u8]>,
}

impl<'a> ResourceSnapshotAuthoring<'a> {
    pub const fn absent() -> Self {
        Self {
            bytes: Presence::Absent,
        }
    }

    pub const fn snapshotted(bytes: &'a [u8]) -> Self {
        Self {
            bytes: Presence::Present(bytes),
        }
    }

    pub(in crate::canonical_scene::store) const fn bytes(self) -> Presence<&'a [u8]> {
        self.bytes
    }
}

/// Narrow appearance-facing view of the session resource snapshot table.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct ResourceSnapshotAuthoringTable<'a> {
    resource_count: usize,
    snapshots: &'a [ResourceSnapshotAuthoring<'a>],
}

impl<'a> ResourceSnapshotAuthoringTable<'a> {
    pub(in crate::canonical_scene::store) const fn new(
        resource_count: usize,
        snapshots: &'a [ResourceSnapshotAuthoring<'a>],
    ) -> Self {
        Self {
            resource_count,
            snapshots,
        }
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) const fn empty() -> Self {
        Self::new(0, &[])
    }

    pub(in crate::canonical_scene::store) const fn resource_count(self) -> usize {
        self.resource_count
    }

    pub(in crate::canonical_scene::store) const fn snapshots(
        self,
    ) -> &'a [ResourceSnapshotAuthoring<'a>] {
        self.snapshots
    }
}

/// One borrowed producer input for every domain of a canonical Scene.
///
/// The store accepts this aggregate as a unit so admission, validation, and
/// publication cannot observe a node graph without its spatial foundation or
/// the appearance, geometry, deformation, and animation domains that qualify
/// the same Scene, or without its source identities and metadata.
#[derive(Debug)]
pub struct SceneAuthoringBatch<'a, E = Infallible> {
    spatial: spatial::SpatialAuthoringBatch<'a>,
    nodes: NodeAuthoringBatch<'a>,
    appearance: appearance::AppearanceAuthoringBatch<'a>,
    geometry: geometry::GeometryAuthoringBatch<'a, E>,
    deformation: deformation::DeformationAuthoringBatch<'a>,
    animations: animation::AnimationAuthoringBatch<'a>,
    profile: ProfileAuthoringBatch<'a>,
}

impl<E> Copy for SceneAuthoringBatch<'_, E> {}
impl<E> Clone for SceneAuthoringBatch<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, E> SceneAuthoringBatch<'a, E> {
    pub const fn with_deformation(
        mut self,
        deformation: deformation::DeformationAuthoringBatch<'a>,
    ) -> Self {
        self.deformation = deformation;
        self
    }

    pub const fn with_profile(mut self, profile: ProfileAuthoringBatch<'a>) -> Self {
        self.profile = profile;
        self
    }

    pub const fn new(
        spatial: spatial::SpatialAuthoringBatch<'a>,
        nodes: NodeAuthoringBatch<'a>,
        appearance: appearance::AppearanceAuthoringBatch<'a>,
        geometry: geometry::GeometryAuthoringBatch<'a, E>,
        deformation: deformation::DeformationAuthoringBatch<'a>,
        animations: animation::AnimationAuthoringBatch<'a>,
        profile: ProfileAuthoringBatch<'a>,
    ) -> Self {
        Self {
            spatial,
            nodes,
            appearance,
            geometry,
            deformation,
            animations,
            profile,
        }
    }

    pub const fn spatial(self) -> spatial::SpatialAuthoringBatch<'a> {
        self.spatial
    }

    pub const fn nodes(self) -> NodeAuthoringBatch<'a> {
        self.nodes
    }

    pub const fn appearance(self) -> appearance::AppearanceAuthoringBatch<'a> {
        self.appearance
    }

    pub const fn geometry(self) -> geometry::GeometryAuthoringBatch<'a, E> {
        self.geometry
    }

    pub const fn deformation(self) -> deformation::DeformationAuthoringBatch<'a> {
        self.deformation
    }

    pub const fn animations(self) -> animation::AnimationAuthoringBatch<'a> {
        self.animations
    }

    pub const fn profile(self) -> ProfileAuthoringBatch<'a> {
        self.profile
    }
}

impl<'a> NodeAuthoringBatch<'a> {
    pub const fn new(
        roots: Presence<&'a [NodeLocalId]>,
        nodes: &'a [NodeAuthoringNode<'a>],
    ) -> Self {
        Self { roots, nodes }
    }

    pub const fn roots(self) -> Presence<&'a [NodeLocalId]> {
        self.roots
    }

    pub const fn nodes(self) -> &'a [NodeAuthoringNode<'a>] {
        self.nodes
    }
}
