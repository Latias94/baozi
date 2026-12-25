use std::fmt;

use baozi_core::{Scene, SceneSpace};

use crate::{
    BakeEulerRotations, BakeTextureTransforms, BatchMaterials, ConvertMaterialsToMetallicRoughness,
    ConvertSpace, FixInfacingNormals, FlipUVs, GenerateBakedTextureTangents, GenerateBounds,
    GenerateLightmapUv, GenerateNormals, GenerateTangents, LimitBoneWeights, NarrowPositionsToF32,
    NormalMode, NormalizeScene, NormalizeVrm, OptimizeGraph, OptimizeMeshes, OptimizeOverdraw,
    OptimizeVertexCache, OptimizeVertexFetch, PackDecalAtlas, PassContext, PostProcessDiagnostic,
    PostProcessError, PostProcessReport, PreTransformVertices, RemoveDegenerates,
    RemoveRedundantMaterials, ReorderSkinPalette, SanitizeAnimations, SanitizeInvalidData,
    SimplifyMesh, SplitByBoneCount, SplitLargeMeshes, Triangulate, UnifyAndJoinVertices,
};

/// A reusable, thread-safe pass over a scene. Passes may leave partial edits on failure.
pub trait PostProcessPass: Send + Sync {
    /// Returns the name used in progress events and tracing.
    fn name(&self) -> &'static str;

    /// Checks configuration and any requirements on the original input scene.
    ///
    /// A pipeline calls this on every resolved pass before running any pass. Check requirements on
    /// intermediate data produced by an earlier pass in [`Self::run`].
    fn validate(&self, _scene: &Scene) -> Result<(), PostProcessError> {
        Ok(())
    }

    /// Transforms the scene in place using the supplied operation context.
    fn run(&self, scene: &mut Scene, context: &mut PassContext<'_>)
    -> Result<(), PostProcessError>;
}

bitflags::bitflags! {
    /// Selects built-in passes for a [`Pipeline`].
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
    pub struct PostProcessFlags: u32 {
        /// Converts the scene to a target coordinate system.
        const CONVERT_SPACE = 1 << 0;
        /// Bakes static node transforms into geometry.
        const PRE_TRANSFORM_VERTICES = 1 << 1;
        /// Converts polygons and connected triangle streams into triangle lists.
        const TRIANGULATE = 1 << 2;
        /// Drops degenerate line and surface faces.
        const REMOVE_DEGENERATES = 1 << 3;
        /// Repairs invalid direction attributes.
        const SANITIZE_INVALID_DATA = 1 << 4;
        /// Repairs inward-facing surfaces on closed components.
        const FIX_INFACING_NORMALS = 1 << 5;
        /// Generates missing triangle normals.
        const GENERATE_NORMALS = 1 << 6;
        /// Generates missing MikkTSpace tangents.
        const GENERATE_TANGENTS = 1 << 7;
        /// Unifies attribute domains and welds equivalent vertices.
        const UNIFY_AND_JOIN_VERTICES = 1 << 8;
        /// Limits and normalizes skin weights per vertex.
        const LIMIT_BONE_WEIGHTS = 1 << 9;
        /// Splits primitives to fit vertex and triangle limits.
        const SPLIT_LARGE_MESHES = 1 << 10;
        /// Reorders indexed triangles for the vertex cache.
        const OPTIMIZE_VERTEX_CACHE = 1 << 11;
        /// Computes local primitive bounds.
        const GENERATE_BOUNDS = 1 << 12;
        /// Reflects V unless space conversion specifies a target UV origin.
        const FLIP_UVS = 1 << 13;
        /// Bakes supported texture transforms into UV channels.
        const BAKE_TEXTURE_TRANSFORMS = 1 << 14;
        /// Splits skinned triangle draws to fit a joint palette limit.
        const SPLIT_BY_BONE_COUNT = 1 << 15;
        /// Deduplicates materials and prunes unused appearance resources.
        const REMOVE_REDUNDANT_MATERIALS = 1 << 16;
        /// Collapses eligible static nodes.
        const OPTIMIZE_GRAPH = 1 << 17;
        /// Merges adjacent triangle draws. An explicit glTF target also packs decals and batches materials.
        const OPTIMIZE_MESHES = 1 << 18;
        /// Reduces the triangle count with quadric error metrics.
        const SIMPLIFY_MESH = 1 << 19;
        /// Reorders opaque triangle clusters to reduce overdraw.
        const OPTIMIZE_OVERDRAW = 1 << 20;
        /// Lays out vertices in the index stream's first-use order.
        const OPTIMIZE_VERTEX_FETCH = 1 << 21;
        /// Narrows mesh positions to finite `f32` before generating attributes.
        const NARROW_POSITIONS_TO_F32 = 1 << 22;
        /// Fits metallic-roughness factors for specular-glossiness and legacy Phong materials.
        const CONVERT_MATERIALS_TO_METALLIC_ROUGHNESS = 1 << 23;
        /// Repairs dirty animation tracks, normalizes quaternions, aligns hemispheres, and sorts markers.
        const SANITIZE_ANIMATIONS = 1 << 24;
        /// Lowers Euler rotation channels into unit, hemisphere-aligned quaternion tracks.
        const BAKE_EULER_ROTATIONS = 1 << 25;
        /// Reorders skin palettes into deterministic DFS pre-order and remaps vertex influences.
        const REORDER_SKIN_PALETTE = 1 << 26;
        /// Upgrades VRM 0.x assets to canonical VRM 1.0 orientation and explicit SpringBone tails.
        const NORMALIZE_VRM = 1 << 27;
    }
}

/// The phases of a pipeline, in execution order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PassStage {
    /// VRM normalization, coordinate conversion, UV reflection, and transform baking.
    /// Triangulation runs first in this stage when the conversion reverses front-face winding.
    SpaceAndTransform,
    /// Triangulation and other topology edits.
    Topology,
    /// Animation sanitization, Euler-to-quaternion baking, and clip slicing.
    Animation,
    /// Removal of degenerates, repair of invalid data, and mesh simplification.
    Cleanup,
    /// Position narrowing, normal generation, UV baking, and tangent generation.
    Attributes,
    /// Attribute domain unification and vertex welding.
    VertexLayout,
    /// Skin palette reordering, skin-weight limits, and geometry splitting.
    Partitioning,
    /// Material conversion, then material, graph, mesh, and vertex access optimization.
    Optimization,
    /// Derived bounds and final custom passes.
    Finalize,
}

impl PassStage {
    const ORDER: [Self; 9] = [
        Self::SpaceAndTransform,
        Self::Topology,
        Self::Animation,
        Self::Cleanup,
        Self::Attributes,
        Self::VertexLayout,
        Self::Partitioning,
        Self::Optimization,
        Self::Finalize,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    Stage(PassStage),
    Before(PostProcessFlags),
    After(PostProcessFlags),
}

type BuiltIn<'a> = (PassStage, PostProcessFlags, &'a dyn PostProcessPass);

macro_rules! engine_presets {
    ($($method:ident => $target:ident),+ $(,)?) => {
        $(
            #[doc = concat!("Adds coordinate conversion to [`SceneSpace::", stringify!($target), "`].")]
            pub fn $method(self) -> Self {
                self.with_target_space(SceneSpace::$target)
            }
        )+
    };
}

/// Runs built-in and custom passes in order after preflighting each pass on the input scene.
///
/// ```
/// use baozi_core::{LogicalMesh, Primitive, Scene, TopologyKind};
/// use baozi_postprocess::{GenerateNormals, PassStage, Pipeline, PostProcessFlags};
///
/// let mut polygon = Primitive::new(
///     TopologyKind::Polygons,
///     vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
/// );
/// polygon.polygon_face_sizes = Some(vec![3]);
/// let mut scene = Scene::default();
/// scene.meshes.push(LogicalMesh::new(vec![polygon]));
/// Pipeline::from_flags(PostProcessFlags::TRIANGULATE)
///     .with_stage(PassStage::Attributes, GenerateNormals::default())
///     .run(&mut scene)?;
/// assert!(scene.meshes[0].primitives[0].normals.is_some());
/// # Ok::<(), baozi_postprocess::PostProcessError>(())
/// ```
#[derive(Default)]
pub struct Pipeline {
    flags: PostProcessFlags,
    target_space: Option<SceneSpace>,
    use_material_tangent_uvs: bool,
    normals: GenerateNormals,
    normalize_vrm: NormalizeVrm,
    sanitize_animations: SanitizeAnimations,
    bake_euler: BakeEulerRotations,
    reorder_skin: ReorderSkinPalette,
    bone_weights: LimitBoneWeights,
    bone_count: SplitByBoneCount,
    split_meshes: SplitLargeMeshes,
    simplify: SimplifyMesh,
    max_batch_extent_meters: Option<f64>,
    passes: Vec<(Placement, Box<dyn PostProcessPass>)>,
}

impl Pipeline {
    /// Starts a pipeline with no enabled passes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a pipeline with the selected built-in passes.
    pub fn from_flags(flags: PostProcessFlags) -> Self {
        Self {
            flags,
            ..Self::default()
        }
    }

    /// Enables additional flagged passes while retaining the pipeline's configuration.
    pub fn with_flags(mut self, flags: PostProcessFlags) -> Self {
        self.flags.insert(flags);
        self
    }

    /// Appends a pass to the end of the [`PassStage::Finalize`] stage.
    pub fn with(self, pass: impl PostProcessPass + 'static) -> Self {
        self.with_stage(PassStage::Finalize, pass)
    }

    /// Appends a pass to the end of a stage, after any built-in passes and their anchors.
    /// Passes added to the same stage run in the order they were added.
    pub fn with_stage(mut self, stage: PassStage, pass: impl PostProcessPass + 'static) -> Self {
        self.passes.push((Placement::Stage(stage), Box::new(pass)));
        self
    }

    /// Fits the scene at the end of [`PassStage::SpaceAndTransform`].
    ///
    /// Normalization uses the space established by any preceding coordinate conversion.
    pub fn with_normalization(self, pass: NormalizeScene) -> Self {
        self.with_stage(PassStage::SpaceAndTransform, pass)
    }

    /// Enables material batching with a finite, positive world-space extent limit in meters.
    /// Unitless scenes are treated as meters. An oversized placement stays separate.
    pub fn with_max_batch_extent_meters(mut self, meters: f64) -> Self {
        self.max_batch_extent_meters = Some(meters);
        self.with_flags(PostProcessFlags::TRIANGULATE)
    }

    /// Triangulates surfaces and fills missing UV1 channels after mesh optimization and batching.
    pub fn with_lightmap_uv(self) -> Self {
        self.with_flags(PostProcessFlags::TRIANGULATE)
            .with(GenerateLightmapUv::default())
    }

    /// Inserts a pass immediately before the slot of a built-in pass.
    ///
    /// Use one named flag. An empty, combined, or unknown flag causes preflight to fail. An anchor
    /// retains its position when its built-in is disabled and follows triangulation if the input
    /// scene requires triangulation before space conversion. Passes sharing an anchor run in the
    /// order they were added.
    pub fn insert_before(
        mut self,
        flag: PostProcessFlags,
        pass: impl PostProcessPass + 'static,
    ) -> Self {
        self.passes.push((Placement::Before(flag), Box::new(pass)));
        self
    }

    /// Inserts a pass immediately after the slot of a built-in pass.
    ///
    /// Uses the same flag and ordering rules as [`Self::insert_before`].
    pub fn insert_after(
        mut self,
        flag: PostProcessFlags,
        pass: impl PostProcessPass + 'static,
    ) -> Self {
        self.passes.push((Placement::After(flag), Box::new(pass)));
        self
    }

    engine_presets!(
        for_gltf => GLTF,
        for_wgpu => WGPU,
        for_vulkan => VULKAN,
        for_opengl => OPENGL,
        for_directx => DIRECTX,
        for_unity => UNITY,
        for_unreal => UNREAL,
        for_blender => BLENDER,
    );

    /// Prepares scene geometry and material factors for a GPU renderer in `space`.
    ///
    /// Converts space and triangulates surfaces before narrowing positions to `f32`. Triangulation
    /// precedes space conversion when front-face winding must be reversed. Lines and points remain
    /// non-triangular. Connected lines may become line lists when unifying attribute domains.
    ///
    /// Generates missing triangle normals and MikkTSpace tangents before unifying the streams
    /// to the vertex domain, so differences at UV or normal seams are preserved. Tangents require
    /// suitable UVs and use the first bound tangent-space UV set where present. Authored tangent
    /// data is retained. Keeps at most four skin influences per vertex and normalizes non-empty
    /// rows.
    ///
    /// Fits metallic-roughness factors with [`ConvertMaterialsToMetallicRoughness`], cleans
    /// animation tracks with [`SanitizeAnimations`], and bakes Euler rotation curves to
    /// hemisphere-aligned quaternions with [`BakeEulerRotations`].
    /// This preset does not bake textures or guarantee renderer capability compatibility.
    pub fn for_gpu(space: SceneSpace) -> Self {
        use PostProcessFlags as Flags;

        Self {
            use_material_tangent_uvs: true,
            ..Self::from_flags(
                Flags::TRIANGULATE
                    | Flags::NARROW_POSITIONS_TO_F32
                    | Flags::GENERATE_NORMALS
                    | Flags::GENERATE_TANGENTS
                    | Flags::UNIFY_AND_JOIN_VERTICES
                    | Flags::CONVERT_MATERIALS_TO_METALLIC_ROUGHNESS
                    | Flags::SANITIZE_ANIMATIONS
                    | Flags::BAKE_EULER_ROTATIONS,
            )
            .with_target_space(space)
            .with_max_bone_weights(4)
        }
    }

    /// Prepares a skinned, animated character or VRM avatar for a GPU engine in `space`.
    ///
    /// Extends [`Self::for_gpu`] with [`NormalizeVrm`] (upgrades VRM 0.x assets to VRM 1.0 facing
    /// and explicit 7 cm SpringBone leaf tails before space conversion; a no-op on non-VRM
    /// scenes), [`ReorderSkinPalette`] (`PromoteToJoints` DFS pre-order when not skipped due to
    /// opaque pointer targets or singular inverse binds), and [`SanitizeAnimations::for_character`]
    /// (which enables non-Euler `Bezier -> CubicSpline` lowering).
    ///
    /// Note that [`.with_sanitize_animations(...)`](Self::with_sanitize_animations) replaces the
    /// entire `SanitizeAnimations` configuration. Start from
    /// `SanitizeAnimations::for_character()` to keep Bézier lowering enabled when setting
    /// `min_key_interval_sec`.
    pub fn for_character(space: SceneSpace) -> Self {
        Self::for_gpu(space)
            .with_normalize_vrm(NormalizeVrm::default())
            .with_sanitize_animations(SanitizeAnimations::for_character())
            .with_reorder_skin_palette(ReorderSkinPalette::default())
    }

    /// Enables smooth normal generation at the given crease angle, in radians.
    pub fn with_normal_angle(mut self, radians: f32) -> Self {
        self.normals.mode = NormalMode::Smooth {
            max_angle_radians: radians,
        };
        self.flags.insert(PostProcessFlags::GENERATE_NORMALS);
        self
    }

    /// Enables VRM 0.x to VRM 1.0 normalization with explicit configuration.
    pub fn with_normalize_vrm(mut self, pass: NormalizeVrm) -> Self {
        self.normalize_vrm = pass;
        self.flags.insert(PostProcessFlags::NORMALIZE_VRM);
        self
    }

    /// Enables animation sanitization with explicit configuration.
    pub fn with_sanitize_animations(mut self, pass: SanitizeAnimations) -> Self {
        self.sanitize_animations = pass;
        self.flags.insert(PostProcessFlags::SANITIZE_ANIMATIONS);
        self
    }

    /// Enables Euler-to-quaternion animation baking with explicit configuration.
    pub fn with_bake_euler_rotations(mut self, pass: BakeEulerRotations) -> Self {
        self.bake_euler = pass;
        self.flags.insert(PostProcessFlags::BAKE_EULER_ROTATIONS);
        self
    }

    /// Enables DFS skin palette reordering with explicit configuration.
    pub fn with_reorder_skin_palette(mut self, pass: ReorderSkinPalette) -> Self {
        self.reorder_skin = pass;
        self.flags.insert(PostProcessFlags::REORDER_SKIN_PALETTE);
        self
    }

    /// Enables the bone-weight pass with the given maximum number of influences per vertex.
    pub fn with_max_bone_weights(mut self, max: usize) -> Self {
        self.bone_weights.max_weights = max;
        self.flags.insert(PostProcessFlags::LIMIT_BONE_WEIGHTS);
        self
    }

    /// Enables splitting skinned triangles to fit the given joint palette size.
    pub fn with_max_bones(mut self, max: usize) -> Self {
        self.bone_count.max_bones = max;
        self.flags.insert(PostProcessFlags::SPLIT_BY_BONE_COUNT);
        self
    }

    /// Enables mesh splitting with the given maximum vertex count per primitive.
    pub fn with_max_mesh_vertices(mut self, max: usize) -> Self {
        self.split_meshes.max_vertices = max;
        self.flags.insert(PostProcessFlags::SPLIT_LARGE_MESHES);
        self
    }

    /// Enables mesh simplification with a target ratio in `(0, 1]`.
    pub fn with_simplify_ratio(mut self, ratio: f32) -> Self {
        self.simplify.target_ratio = ratio;
        self.simplify.target_triangles = None;
        self.flags.insert(PostProcessFlags::SIMPLIFY_MESH);
        self
    }

    /// Enables mesh simplification and replaces its configuration.
    pub fn with_simplify(mut self, simplify: SimplifyMesh) -> Self {
        self.simplify = simplify;
        self.flags.insert(PostProcessFlags::SIMPLIFY_MESH);
        self
    }

    /// Adds coordinate conversion to the flagged passes.
    pub fn with_target_space(mut self, target_space: SceneSpace) -> Self {
        self.target_space = Some(target_space);
        self.flags.insert(PostProcessFlags::CONVERT_SPACE);
        self
    }

    /// Enables triangulation, normal generation, and vertex welding.
    pub fn realtime_fast() -> Self {
        Self::from_flags(
            PostProcessFlags::TRIANGULATE
                | PostProcessFlags::GENERATE_NORMALS
                | PostProcessFlags::UNIFY_AND_JOIN_VERTICES,
        )
    }

    /// Adds geometry cleanup, tangents, bone-weight limits, and bounds to the fast preset.
    pub fn realtime_quality() -> Self {
        Self::from_flags(
            Self::realtime_fast().flags
                | PostProcessFlags::REMOVE_DEGENERATES
                | PostProcessFlags::SANITIZE_INVALID_DATA
                | PostProcessFlags::GENERATE_TANGENTS
                | PostProcessFlags::LIMIT_BONE_WEIGHTS
                | PostProcessFlags::GENERATE_BOUNDS,
        )
    }

    /// Adds UV baking, mesh splitting, and material, graph, mesh, and cache optimization.
    pub fn max_quality() -> Self {
        Self::from_flags(
            Self::realtime_quality().flags
                | PostProcessFlags::FIX_INFACING_NORMALS
                | PostProcessFlags::BAKE_TEXTURE_TRANSFORMS
                | PostProcessFlags::SPLIT_BY_BONE_COUNT
                | PostProcessFlags::SPLIT_LARGE_MESHES
                | PostProcessFlags::REMOVE_REDUNDANT_MATERIALS
                | PostProcessFlags::OPTIMIZE_GRAPH
                | PostProcessFlags::OPTIMIZE_MESHES
                | PostProcessFlags::OPTIMIZE_VERTEX_CACHE,
        )
    }

    /// Runs the pipeline on structurally valid geometry and returns any diagnostics.
    ///
    /// All passes validate the original scene before any pass runs.
    pub fn run(&self, scene: &mut Scene) -> Result<Vec<PostProcessDiagnostic>, PostProcessError> {
        self.run_report(scene)
            .map(PostProcessReport::into_diagnostics)
    }

    /// Runs with a default context and returns retained diagnostics and omission counts.
    pub fn run_report(&self, scene: &mut Scene) -> Result<PostProcessReport, PostProcessError> {
        let mut context = PassContext::default();
        self.run_with(scene, &mut context)?;
        Ok(context.into_report())
    }

    /// Runs with caller-provided cancellation, deadline, resource limits, progress, and diagnostics.
    ///
    /// All passes validate the original scene before any pass runs. Pass or final validation
    /// failures during execution can leave partial edits in the scene.
    /// Use [`PassContext::into_report`] to retrieve the diagnostics and omission counts.
    pub fn run_with(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        type Flags = PostProcessFlags;
        use PassStage::*;

        context.check_cancelled()?;
        let target = self.target_space.unwrap_or(SceneSpace::WGPU);
        let conversion = ConvertSpace::new(target);
        let triangulate_early = self
            .flags
            .contains(Flags::CONVERT_SPACE | Flags::TRIANGULATE)
            && conversion.changes_front_winding(scene.space);
        let triangulation: BuiltIn<'_> = (
            if triangulate_early {
                SpaceAndTransform
            } else {
                Topology
            },
            Flags::TRIANGULATE,
            &Triangulate,
        );
        let flip_uvs: &dyn PostProcessPass =
            if self.flags.contains(Flags::CONVERT_SPACE) && target.uv_origin.is_some() {
                &SkipUvFlip
            } else {
                &FlipUVs
            };
        let vrm_normalize: BuiltIn<'_> =
            (SpaceAndTransform, Flags::NORMALIZE_VRM, &self.normalize_vrm);
        let transforms: [BuiltIn<'_>; 3] = [
            (SpaceAndTransform, Flags::CONVERT_SPACE, &conversion),
            (SpaceAndTransform, Flags::FLIP_UVS, flip_uvs),
            (
                SpaceAndTransform,
                Flags::PRE_TRANSFORM_VERTICES,
                &PreTransformVertices,
            ),
        ];

        let mesh_vertex_limit = self
            .flags
            .contains(Flags::SPLIT_LARGE_MESHES)
            .then_some(self.split_meshes.max_vertices);
        let gltf = self.target_space == Some(SceneSpace::GLTF);
        let pack_decals = gltf && self.flags.contains(Flags::OPTIMIZE_MESHES);
        let extent = self.max_batch_extent_meters;
        let mesh_optimization = OptimizeMeshes::default()
            .with_max_vertices(mesh_vertex_limit)
            .with_placement_topology_preserved(pack_decals || extent.is_some());
        let batch_materials = BatchMaterials::default().with_max_vertices(mesh_vertex_limit);
        let batch_materials = match extent {
            Some(meters) => batch_materials.with_max_batch_extent_meters(meters),
            None => batch_materials,
        };
        let batch_materials = if gltf {
            batch_materials.for_gltf_output()
        } else {
            batch_materials
        };
        let material_batching: &[&dyn PostProcessPass] = match (pack_decals, extent) {
            (true, _) => &[&PackDecalAtlas, &batch_materials],
            (false, Some(_)) => &[&batch_materials],
            (false, None) => &[],
        };
        let tangent_generation = GenerateTangents::default();
        let tangents: &dyn PostProcessPass = if self.use_material_tangent_uvs
            || self.flags.contains(Flags::BAKE_TEXTURE_TRANSFORMS)
        {
            &GenerateBakedTextureTangents
        } else {
            &tangent_generation
        };
        let redundant_materials = RemoveRedundantMaterials::default();
        let graph_optimization = OptimizeGraph::default();
        let overdraw = OptimizeOverdraw::default();
        let animation_steps: [BuiltIn<'_>; 2] = [
            (
                Animation,
                Flags::SANITIZE_ANIMATIONS,
                &self.sanitize_animations,
            ),
            (Animation, Flags::BAKE_EULER_ROTATIONS, &self.bake_euler),
        ];
        let steps: &[BuiltIn<'_>] = &[
            (Cleanup, Flags::REMOVE_DEGENERATES, &RemoveDegenerates),
            (Cleanup, Flags::SANITIZE_INVALID_DATA, &SanitizeInvalidData),
            (Cleanup, Flags::SIMPLIFY_MESH, &self.simplify),
            (Cleanup, Flags::FIX_INFACING_NORMALS, &FixInfacingNormals),
            (
                Attributes,
                Flags::NARROW_POSITIONS_TO_F32,
                &NarrowPositionsToF32,
            ),
            (Attributes, Flags::GENERATE_NORMALS, &self.normals),
            (
                Attributes,
                Flags::BAKE_TEXTURE_TRANSFORMS,
                &BakeTextureTransforms,
            ),
            (Attributes, Flags::GENERATE_TANGENTS, tangents),
            (
                VertexLayout,
                Flags::UNIFY_AND_JOIN_VERTICES,
                &UnifyAndJoinVertices,
            ),
            (
                Partitioning,
                Flags::REORDER_SKIN_PALETTE,
                &self.reorder_skin,
            ),
            (Partitioning, Flags::LIMIT_BONE_WEIGHTS, &self.bone_weights),
            (Partitioning, Flags::SPLIT_BY_BONE_COUNT, &self.bone_count),
            (Partitioning, Flags::SPLIT_LARGE_MESHES, &self.split_meshes),
            (
                Optimization,
                Flags::CONVERT_MATERIALS_TO_METALLIC_ROUGHNESS,
                &ConvertMaterialsToMetallicRoughness,
            ),
            (
                Optimization,
                Flags::REMOVE_REDUNDANT_MATERIALS,
                &redundant_materials,
            ),
            (Optimization, Flags::OPTIMIZE_GRAPH, &graph_optimization),
            (Optimization, Flags::OPTIMIZE_MESHES, &mesh_optimization),
            (
                Optimization,
                Flags::OPTIMIZE_VERTEX_CACHE,
                &OptimizeVertexCache,
            ),
            (Optimization, Flags::OPTIMIZE_OVERDRAW, &overdraw),
            (
                Optimization,
                Flags::OPTIMIZE_VERTEX_FETCH,
                &OptimizeVertexFetch,
            ),
            (Finalize, Flags::GENERATE_BOUNDS, &GenerateBounds),
        ];
        let built_ins = std::iter::once(vrm_normalize)
            .chain(triangulate_early.then_some(triangulation))
            .chain(transforms)
            .chain((!triangulate_early).then_some(triangulation))
            .chain(animation_steps)
            .chain(steps.iter().copied());
        let passes = self.resolve(built_ins, material_batching)?;

        for pass in &passes {
            context.check_cancelled()?;
            pass.validate(scene)?;
        }
        for (index, pass) in passes.iter().enumerate() {
            context.check_cancelled()?;
            let name = pass.name();
            let fraction = (index as f32 / passes.len() as f32).min(1.0 - f32::EPSILON);
            context.report_progress(name, fraction);
            context.check_cancelled()?;
            #[cfg(feature = "tracing")]
            let _span = tracing::debug_span!("prepare scene", pass = name).entered();
            let end = (index + 1) as f32 / passes.len() as f32;
            let previous = context.pass_progress.replace((fraction, end));
            let result = pass.run(scene, context);
            context.pass_progress = previous;
            result?;
        }
        context.check_cancelled()?;
        if let Some(token) = context.cancellation() {
            scene.validate_with_cancellation(token)?;
        } else {
            scene.validate()?;
        }
        context.check_cancelled()?;
        context.report_progress("complete", 1.0);
        context.check_cancelled()
    }

    fn resolve<'a>(
        &'a self,
        built_ins: impl Iterator<Item = BuiltIn<'a>>,
        material_batching: &[&'a dyn PostProcessPass],
    ) -> Result<Vec<&'a dyn PostProcessPass>, PostProcessError> {
        for (placement, _) in &self.passes {
            if let Placement::Before(flag) | Placement::After(flag) = placement
                && (!flag.bits().is_power_of_two() || !PostProcessFlags::all().contains(*flag))
            {
                return Err(PostProcessError::invalid(format!(
                    "pass anchor must be one built-in pass flag, got {flag:?}"
                )));
            }
        }

        let mut passes = Vec::new();
        passes.try_reserve_exact(
            self.passes.len() + self.flags.bits().count_ones() as usize + material_batching.len(),
        )?;
        let mut built_ins = built_ins.peekable();
        for stage in PassStage::ORDER {
            while let Some((_, flag, pass)) = built_ins.next_if(|(slot, _, _)| *slot == stage) {
                // Batch in the original sibling scopes, before graph optimization folds them.
                if flag == PostProcessFlags::OPTIMIZE_GRAPH {
                    passes.extend(material_batching.iter().copied());
                }
                passes.extend(self.passes_at(Placement::Before(flag)));
                if self.flags.contains(flag) {
                    passes.push(pass);
                }
                passes.extend(self.passes_at(Placement::After(flag)));
            }
            passes.extend(self.passes_at(Placement::Stage(stage)));
        }
        debug_assert!(
            built_ins.next().is_none(),
            "all built-in passes must follow PassStage::ORDER"
        );
        Ok(passes)
    }

    fn passes_at(&self, placement: Placement) -> impl Iterator<Item = &dyn PostProcessPass> {
        self.passes
            .iter()
            .filter_map(move |(slot, pass)| (*slot == placement).then_some(pass.as_ref()))
    }
}

impl fmt::Debug for Pipeline {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let passes: Vec<_> = self
            .passes
            .iter()
            .map(|(slot, pass)| (slot, pass.name()))
            .collect();
        formatter
            .debug_struct("Pipeline")
            .field("flags", &self.flags)
            .field("target_space", &self.target_space)
            .field("use_material_tangent_uvs", &self.use_material_tangent_uvs)
            .field("normals", &self.normals)
            .field("bone_weights", &self.bone_weights)
            .field("bone_count", &self.bone_count)
            .field("split_meshes", &self.split_meshes)
            .field("simplify", &self.simplify)
            .field("max_batch_extent_meters", &self.max_batch_extent_meters)
            .field("passes", &passes)
            .finish()
    }
}

struct SkipUvFlip;

impl PostProcessPass for SkipUvFlip {
    fn name(&self) -> &'static str {
        FlipUVs.name()
    }

    fn run(&self, _: &mut Scene, context: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        context.warn(
            self.name(),
            "skipped UV flip in favor of the target UV origin",
        );
        Ok(())
    }
}
