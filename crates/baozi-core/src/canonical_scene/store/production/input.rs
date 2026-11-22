use std::convert::Infallible;

use crate::entity::AuthoredTransform;
use crate::scene_space::SceneSpace;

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

/// Observed resources, source identities, optional direct origins, and descriptive metadata.
#[derive(Debug, Clone, Copy)]
pub struct ProfileAuthoringBatch<'a> {
    resources: &'a [source::ObservedResourceAuthoring<'a>],
    source_identities: &'a [source::SourceIdentityAuthoring<'a>],
    source_origins: &'a [source::SourceOriginAuthoring],
    metadata: metadata::MetadataAuthoringBatch<'a>,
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
}

/// One producer input for every domain, with exclusive geometry attribute rows.
///
/// The store accepts this aggregate as a unit so admission, validation, and
/// publication cannot observe a node graph without its spatial foundation or
/// the appearance, geometry, deformation, and animation domains that qualify
/// the same Scene, or without its source identities and metadata.
/// Start with [`Self::from_nodes`] for a static source and add its present domains,
/// or use [`Self::new`] for complete domain tables. The batch borrows its input
/// through submission. Omitted spatial declarations remain unknown.
#[derive(Debug)]
#[must_use = "submit the Scene authoring batch through ParseContext::submit"]
pub struct SceneAuthoringBatch<'common, 'geometry, 'source, E = Infallible> {
    spatial: spatial::SpatialAuthoringBatch<'common>,
    nodes: NodeAuthoringBatch<'common>,
    appearance: appearance::AppearanceAuthoringBatch<'common>,
    geometry: geometry::GeometryAuthoringBatch<'geometry, 'source, E>,
    deformation: deformation::DeformationAuthoringBatch<'common>,
    animations: animation::AnimationAuthoringBatch<'common>,
    profile: ProfileAuthoringBatch<'common>,
}

impl<'common, 'geometry, 'source> SceneAuthoringBatch<'common, 'geometry, 'source> {
    /// Starts from the actual root declaration and nodes with the other domains empty.
    pub const fn from_nodes(
        roots: Presence<&'common [NodeLocalId]>,
        nodes: &'common [NodeAuthoringNode<'common>],
    ) -> Self {
        Self::new(
            spatial::SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
            NodeAuthoringBatch::new(roots, nodes),
            appearance::AppearanceAuthoringBatch::empty(),
            geometry::GeometryAuthoringBatch::empty(),
            deformation::DeformationAuthoringBatch::empty(),
            animation::AnimationAuthoringBatch::empty(),
            ProfileAuthoringBatch::empty(),
        )
    }
}

impl<'common, 'geometry, 'source, E> SceneAuthoringBatch<'common, 'geometry, 'source, E> {
    /// Uses explicit source space declarations without transforming any data.
    pub const fn with_scene_space(mut self, scene_space: &'common SceneSpace) -> Self {
        self.spatial = spatial::SpatialAuthoringBatch::new(
            scene_space,
            self.spatial.cameras(),
            self.spatial.lights(),
        );
        self
    }

    /// Borrows complete camera and light definitions. Their placement belongs to the nodes.
    pub const fn with_spatial_definitions(
        mut self,
        cameras: &'common [crate::CameraProjection],
        lights: &'common [crate::LightDefinition],
    ) -> Self {
        self.spatial =
            spatial::SpatialAuthoringBatch::new(self.spatial.scene_space(), cameras, lights);
        self
    }

    /// Borrows geometry in authoring order and exclusively lends the attribute rows.
    /// The source readers determine the batch's numerical source error type.
    pub const fn with_geometry<S>(
        self,
        logical_meshes: &'geometry [geometry::GeometryLogicalMeshAuthoring<'source>],
        primitives: &'geometry [geometry::GeometryPrimitiveAuthoring<'source, S>],
        attributes: &'geometry mut [geometry::GeometryAttributeAuthoring<'source, S>],
        mesh_instances: &'geometry [geometry::GeometryMeshInstanceAuthoring],
    ) -> SceneAuthoringBatch<'common, 'geometry, 'source, S> {
        SceneAuthoringBatch::new(
            self.spatial,
            self.nodes,
            self.appearance,
            geometry::GeometryAuthoringBatch::new(
                logical_meshes,
                primitives,
                attributes,
                mesh_instances,
            ),
            self.deformation,
            self.animations,
            self.profile,
        )
    }

    /// Borrows appearance and keeps session-resource references for submission.
    pub const fn with_appearance(
        mut self,
        images: &'common [appearance::ImageAuthoring<'common>],
        samplers: &'common [appearance::SamplerAuthoring],
        textures: &'common [appearance::TextureAuthoring],
        bindings: &'common [appearance::MaterialBindingAuthoring<'common>],
        materials: &'common [appearance::MaterialAuthoring<'common>],
    ) -> Self {
        self.appearance = appearance::AppearanceAuthoringBatch::new(
            images, samplers, textures, bindings, materials,
        );
        self
    }

    /// Adds metadata while preserving the supplied source identities and origins.
    pub const fn with_metadata(
        mut self,
        metadata: metadata::MetadataAuthoringBatch<'common>,
    ) -> Self {
        self.profile = self.profile.with_metadata(metadata);
        self
    }

    /// Borrows animation channels and their source data.
    pub const fn with_animations(
        mut self,
        animations: animation::AnimationAuthoringBatch<'common>,
    ) -> Self {
        self.animations = animations;
        self
    }

    /// Borrows deformation input. Empty tables request the corresponding geometry-aligned defaults.
    pub const fn with_deformation(
        mut self,
        deformation: deformation::DeformationAuthoringBatch<'common>,
    ) -> Self {
        self.deformation = deformation;
        self
    }

    /// Supplies observed resources, direct source identities and origins, and metadata.
    pub const fn with_profile(mut self, profile: ProfileAuthoringBatch<'common>) -> Self {
        self.profile = profile;
        self
    }

    pub const fn new(
        spatial: spatial::SpatialAuthoringBatch<'common>,
        nodes: NodeAuthoringBatch<'common>,
        appearance: appearance::AppearanceAuthoringBatch<'common>,
        geometry: geometry::GeometryAuthoringBatch<'geometry, 'source, E>,
        deformation: deformation::DeformationAuthoringBatch<'common>,
        animations: animation::AnimationAuthoringBatch<'common>,
        profile: ProfileAuthoringBatch<'common>,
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

    pub const fn spatial(&self) -> spatial::SpatialAuthoringBatch<'common> {
        self.spatial
    }

    pub const fn nodes(&self) -> NodeAuthoringBatch<'common> {
        self.nodes
    }

    pub const fn appearance(&self) -> appearance::AppearanceAuthoringBatch<'common> {
        self.appearance
    }

    pub const fn geometry(&self) -> &geometry::GeometryAuthoringBatch<'geometry, 'source, E> {
        &self.geometry
    }

    pub const fn deformation(&self) -> deformation::DeformationAuthoringBatch<'common> {
        self.deformation
    }

    pub const fn animations(&self) -> animation::AnimationAuthoringBatch<'common> {
        self.animations
    }

    pub const fn profile(&self) -> ProfileAuthoringBatch<'common> {
        self.profile
    }

    pub(in crate::canonical_scene::store) fn into_geometry(
        self,
    ) -> geometry::GeometryAuthoringBatch<'geometry, 'source, E> {
        self.geometry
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
