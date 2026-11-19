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
/// Attribute rows are borrowed exclusively so completed owned fields can move into the Scene.
/// Common tables and geometry sources have independent borrows, permitting local resource
/// completion without extending the exclusive attribute loan.
///
/// Images may carry encoded bytes, reference primary-document resource zero, or reference an
/// acquired dependency registered with [`crate::ParseContext::resource`]. Metadata, deformation,
/// animation and direct source origins compose over the same existing authoring tables.
/// [`crate::ParseContext::submit_complete`] accepts a bulk [`SceneAuthoringBatch`] through the
/// same completion path.
/// All input passes through the same checked Scene construction and publication boundary.
#[derive(Debug)]
#[must_use = "submit borrowed static Scene input through ParseContext::submit"]
pub struct StaticSceneBuilder<'common, 'geometry, 'source, E = Infallible> {
    scene_space: &'common SceneSpace,
    cameras: &'common [CameraProjection],
    lights: &'common [LightDefinition],
    roots: Presence<&'common [NodeLocalId]>,
    nodes: &'common [NodeAuthoringNode<'common>],
    logical_meshes: &'geometry [GeometryLogicalMeshAuthoring<'source>],
    primitives: &'geometry [GeometryPrimitiveAuthoring<'source, E>],
    attributes: &'geometry mut [GeometryAttributeAuthoring<'source, E>],
    mesh_instances: &'geometry [GeometryMeshInstanceAuthoring],
    images: &'common [ImageAuthoring<'common>],
    samplers: &'common [SamplerAuthoring],
    textures: &'common [TextureAuthoring],
    bindings: &'common [MaterialBindingAuthoring<'common>],
    materials: &'common [MaterialAuthoring<'common>],
    deformation: DeformationAuthoringBatch<'common>,
    animations: AnimationAuthoringBatch<'common>,
    profile: ProfileAuthoringBatch<'common>,
}

impl<'common, 'geometry, 'source> StaticSceneBuilder<'common, 'geometry, 'source> {
    /// Starts a static Scene, preserving absent and present-empty root declarations.
    pub const fn new(
        roots: Presence<&'common [NodeLocalId]>,
        nodes: &'common [NodeAuthoringNode<'common>],
    ) -> Self {
        Self {
            scene_space: &UNKNOWN_SPACE,
            cameras: &[],
            lights: &[],
            roots,
            nodes,
            logical_meshes: &[],
            primitives: &[],
            attributes: &mut [],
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

impl<'common, 'geometry, 'source, E: Copy> StaticSceneBuilder<'common, 'geometry, 'source, E> {
    /// Uses explicit source space declarations without transforming any input.
    pub const fn with_scene_space(mut self, scene_space: &'common SceneSpace) -> Self {
        self.scene_space = scene_space;
        self
    }

    /// Borrows complete camera/light definitions; placement remains node-owned.
    pub const fn with_spatial_definitions(
        mut self,
        cameras: &'common [CameraProjection],
        lights: &'common [LightDefinition],
    ) -> Self {
        self.cameras = cameras;
        self.lights = lights;
        self
    }

    /// Exclusively borrows attribute rows and borrows the other geometry tables in producer order.
    pub const fn with_geometry<S: Copy>(
        self,
        logical_meshes: &'geometry [GeometryLogicalMeshAuthoring<'source>],
        primitives: &'geometry [GeometryPrimitiveAuthoring<'source, S>],
        attributes: &'geometry mut [GeometryAttributeAuthoring<'source, S>],
        mesh_instances: &'geometry [GeometryMeshInstanceAuthoring],
    ) -> StaticSceneBuilder<'common, 'geometry, 'source, S> {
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
        images: &'common [ImageAuthoring<'common>],
        samplers: &'common [SamplerAuthoring],
        textures: &'common [TextureAuthoring],
        bindings: &'common [MaterialBindingAuthoring<'common>],
        materials: &'common [MaterialAuthoring<'common>],
    ) -> Self {
        self.images = images;
        self.samplers = samplers;
        self.textures = textures;
        self.bindings = bindings;
        self.materials = materials;
        self
    }

    pub const fn with_metadata(mut self, metadata: MetadataAuthoringBatch<'common>) -> Self {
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
        deformation: DeformationAuthoringBatch<'common>,
    ) -> Self {
        self.deformation = deformation;
        self
    }

    pub const fn with_animations(mut self, animations: AnimationAuthoringBatch<'common>) -> Self {
        self.animations = animations;
        self
    }

    /// Supplies explicit resource rows, source identities, metadata, and known source origins.
    ///
    /// Explicit resource rows can carry image bytes through
    /// [`super::ObservedResourceAuthoring::with_snapshot_bytes`].
    /// Registering a dependency with [`crate::ParseContext::resource`] lets the session
    /// supply the resource rows instead.
    pub const fn with_profile(mut self, profile: ProfileAuthoringBatch<'common>) -> Self {
        self.profile = profile;
        self
    }

    pub(crate) const fn into_batch(self) -> SceneAuthoringBatch<'common, 'geometry, 'source, E> {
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
