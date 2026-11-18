//! Borrowed static Scene input with session-owned resource snapshots.

use std::convert::Infallible;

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
/// each omitted deformation table. Submission resolves image bytes through their resource rows.
/// A producer may supply direct declaration origins for actual source objects; omitted origins
/// remain absent.
///
/// Images may carry encoded bytes, reference primary-document resource zero, or reference an
/// acquired dependency registered with [`crate::ParseContext::resource`]. Metadata, deformation,
/// animation and direct source origins compose over the same existing authoring tables.
/// [`crate::ParseContext::submit_complete`] accepts a bulk [`SceneAuthoringBatch`] through the
/// same completion path.
/// All input passes through the same checked Scene construction and publication boundary.
#[derive(Debug, Clone, Copy)]
#[must_use = "submit borrowed static Scene input through ParseContext::submit"]
pub struct StaticSceneBuilder<'input, E = Infallible> {
    scene_space: &'input SceneSpace,
    cameras: &'input [CameraProjection],
    lights: &'input [LightDefinition],
    roots: Presence<&'input [NodeLocalId]>,
    nodes: &'input [NodeAuthoringNode<'input>],
    logical_meshes: &'input [GeometryLogicalMeshAuthoring<'input>],
    primitives: &'input [GeometryPrimitiveAuthoring<'input, E>],
    attributes: &'input [GeometryAttributeAuthoring<'input, E>],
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
}

impl<'input, E: Copy> StaticSceneBuilder<'input, E> {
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
    pub const fn with_geometry<S: Copy>(
        self,
        logical_meshes: &'input [GeometryLogicalMeshAuthoring<'input>],
        primitives: &'input [GeometryPrimitiveAuthoring<'input, S>],
        attributes: &'input [GeometryAttributeAuthoring<'input, S>],
        mesh_instances: &'input [GeometryMeshInstanceAuthoring],
    ) -> StaticSceneBuilder<'input, S> {
        StaticSceneBuilder {
            scene_space: self.scene_space,
            cameras: self.cameras,
            lights: self.lights,
            roots: self.roots,
            nodes: self.nodes,
            logical_meshes,
            primitives,
            attributes,
            mesh_instances,
            images: self.images,
            samplers: self.samplers,
            textures: self.textures,
            bindings: self.bindings,
            materials: self.materials,
            deformation: self.deformation,
            animations: self.animations,
            profile: self.profile,
        }
    }

    /// Borrows appearance tables. Session images resolve their referenced resource snapshots.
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

    /// Supplies explicit resource rows, source identities, metadata, and known source origins.
    ///
    /// Explicit resource rows can carry image bytes through
    /// [`super::ObservedResourceAuthoring::with_snapshot_bytes`].
    /// Registering a dependency with [`crate::ParseContext::resource`] lets the session
    /// supply the resource rows instead.
    pub const fn with_profile(mut self, profile: ProfileAuthoringBatch<'input>) -> Self {
        self.profile = profile;
        self
    }

    pub(crate) const fn into_batch(self) -> SceneAuthoringBatch<'input, E> {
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
