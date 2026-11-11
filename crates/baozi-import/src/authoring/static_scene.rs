//! Borrowed static Scene input with session-owned document provenance.

use super::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, CameraProjection, DeformationAuthoringBatch,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, ImageAuthoring, LightDefinition,
    MaterialAuthoring, MaterialBindingAuthoring, MetadataAuthoringBatch, NodeAuthoringBatch,
    NodeAuthoringNode, NodeLocalId, Presence, ProfileAuthoringBatch, SamplerAuthoring,
    SceneAuthoringBatch, SceneSpace, SpatialAuthoringBatch, TextureAuthoring,
};

static UNKNOWN_SPACE: SceneSpace = SceneSpace::UNKNOWN;

/// Borrowed node, spatial, geometry, and appearance input for a static Scene.
///
/// Construction allocates nothing. Space declarations default to unknown; geometry and
/// appearance default to empty. Core construction writes geometry-aligned final defaults for
/// each omitted deformation table. Submission supplies document source identities using the
/// selected format and cached content digests.
/// Missing owner rows use the primary document source, while session-resource image owners
/// follow their referenced resource. Submission does not invent per-object locators or
/// generated-operation provenance.
///
/// Images may carry encoded bytes, reference primary-document resource zero, or reference an
/// acquired dependency registered with [`crate::ParseContext::resource`]. Metadata, deformation,
/// animation and finer provenance compose over the same existing authoring tables.
/// [`crate::ParseContext::submit_complete`] accepts a bulk [`SceneAuthoringBatch`] through the
/// same completion path.
/// All input passes through the same checked Scene construction and publication boundary.
#[derive(Debug, Clone, Copy)]
#[must_use = "submit borrowed static Scene input through ParseContext::submit"]
pub struct StaticSceneBuilder<'input> {
    scene_space: &'input SceneSpace,
    cameras: &'input [CameraProjection],
    lights: &'input [LightDefinition],
    roots: Presence<&'input [NodeLocalId]>,
    nodes: &'input [NodeAuthoringNode<'input>],
    logical_meshes: &'input [GeometryLogicalMeshAuthoring<'input>],
    primitives: &'input [GeometryPrimitiveAuthoring<'input>],
    attributes: &'input [GeometryAttributeAuthoring<'input>],
    mesh_instances: &'input [GeometryMeshInstanceAuthoring],
    images: &'input [ImageAuthoring<'input>],
    samplers: &'input [SamplerAuthoring],
    textures: &'input [TextureAuthoring],
    bindings: &'input [MaterialBindingAuthoring<'input>],
    materials: &'input [MaterialAuthoring<'input>],
    deformation: DeformationAuthoringBatch<'input>,
    animations: AnimationAuthoringBatch<'input>,
    profile: ProfileAuthoringBatch<'input>,
}

impl<'input> StaticSceneBuilder<'input> {
    /// Starts a static Scene, preserving absent and present-empty root declarations.
    pub const fn new(
        roots: Presence<&'input [NodeLocalId]>,
        nodes: &'input [NodeAuthoringNode<'input>],
    ) -> Self {
        Self {
            scene_space: &UNKNOWN_SPACE,
            cameras: &[],
            lights: &[],
            roots,
            nodes,
            logical_meshes: &[],
            primitives: &[],
            attributes: &[],
            mesh_instances: &[],
            images: &[],
            samplers: &[],
            textures: &[],
            bindings: &[],
            materials: &[],
            deformation: DeformationAuthoringBatch::empty(),
            animations: AnimationAuthoringBatch::empty(),
            profile: ProfileAuthoringBatch::empty(),
        }
    }

    /// Uses explicit source space declarations without transforming any input.
    pub const fn with_scene_space(mut self, scene_space: &'input SceneSpace) -> Self {
        self.scene_space = scene_space;
        self
    }

    /// Borrows complete camera/light definitions; placement remains node-owned.
    pub const fn with_spatial_definitions(
        mut self,
        cameras: &'input [CameraProjection],
        lights: &'input [LightDefinition],
    ) -> Self {
        self.cameras = cameras;
        self.lights = lights;
        self
    }

    /// Borrows the existing flat geometry tables in their producer-local order.
    pub const fn with_geometry(
        mut self,
        logical_meshes: &'input [GeometryLogicalMeshAuthoring<'input>],
        primitives: &'input [GeometryPrimitiveAuthoring<'input>],
        attributes: &'input [GeometryAttributeAuthoring<'input>],
        mesh_instances: &'input [GeometryMeshInstanceAuthoring],
    ) -> Self {
        self.logical_meshes = logical_meshes;
        self.primitives = primitives;
        self.attributes = attributes;
        self.mesh_instances = mesh_instances;
        self
    }

    /// Borrows appearance tables. Acquired images receive their referenced resource's source;
    /// other missing owner rows receive the primary document source.
    pub const fn with_appearance(
        mut self,
        images: &'input [ImageAuthoring<'input>],
        samplers: &'input [SamplerAuthoring],
        textures: &'input [TextureAuthoring],
        bindings: &'input [MaterialBindingAuthoring<'input>],
        materials: &'input [MaterialAuthoring<'input>],
    ) -> Self {
        self.images = images;
        self.samplers = samplers;
        self.textures = textures;
        self.bindings = bindings;
        self.materials = materials;
        self
    }

    pub const fn with_metadata(mut self, metadata: MetadataAuthoringBatch<'input>) -> Self {
        self.profile = self.profile.with_metadata(metadata);
        self
    }

    /// Borrows authored deformation without expanding omitted geometry-aligned tables.
    ///
    /// Each empty logical-mesh, primitive, or mesh-instance table independently requests final
    /// defaults from Core. A nonempty table must match its geometry cardinality exactly.
    /// Explicit present-empty influence rows and morph overrides retain their authored presence.
    pub const fn with_deformation(
        mut self,
        deformation: DeformationAuthoringBatch<'input>,
    ) -> Self {
        self.deformation = deformation;
        self
    }

    pub const fn with_animations(mut self, animations: AnimationAuthoringBatch<'input>) -> Self {
        self.animations = animations;
        self
    }

    /// Supplies finer source identities and only the owner rows whose source is known.
    pub const fn with_profile(mut self, profile: ProfileAuthoringBatch<'input>) -> Self {
        self.profile = profile;
        self
    }

    pub(crate) const fn into_batch(self) -> SceneAuthoringBatch<'input> {
        SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(self.scene_space, self.cameras, self.lights),
            NodeAuthoringBatch::new(self.roots, self.nodes),
            AppearanceAuthoringBatch::new(
                self.images,
                self.samplers,
                self.textures,
                self.bindings,
                self.materials,
            ),
            GeometryAuthoringBatch::new(
                self.logical_meshes,
                self.primitives,
                self.attributes,
                self.mesh_instances,
            ),
            self.deformation,
            self.animations,
            self.profile,
        )
    }
}
