use baozi_core::{Scene, SceneSpace};

use crate::{
    BakeTextureTransforms, ConvertSpace, FixInfacingNormals, FlipUVs, GenerateBounds,
    GenerateNormals, GenerateTangents, LimitBoneWeights, NormalMode, OptimizeGraph, OptimizeMeshes,
    OptimizeVertexCache, PassContext, PostProcessDiagnostic, PostProcessError,
    PreTransformVertices, RemoveDegenerates, RemoveRedundantMaterials, SanitizeInvalidData,
    SplitByBoneCount, SplitLargeMeshes, Triangulate, UnifyAndJoinVertices,
    passes::GenerateBakedTextureTangents,
};

/// A reusable, thread-safe pass over a scene. Passes may leave partial edits on failure.
pub trait PostProcessPass: Send + Sync {
    fn name(&self) -> &'static str;
    fn run(&self, scene: &mut Scene, context: &mut PassContext<'_>)
    -> Result<(), PostProcessError>;
}

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
    pub struct PostProcessFlags: u32 {
        const CONVERT_SPACE = 1 << 0;
        const PRE_TRANSFORM_VERTICES = 1 << 1;
        const TRIANGULATE = 1 << 2;
        const REMOVE_DEGENERATES = 1 << 3;
        const SANITIZE_INVALID_DATA = 1 << 4;
        const FIX_INFACING_NORMALS = 1 << 5;
        const GENERATE_NORMALS = 1 << 6;
        const GENERATE_TANGENTS = 1 << 7;
        const UNIFY_AND_JOIN_VERTICES = 1 << 8;
        const LIMIT_BONE_WEIGHTS = 1 << 9;
        const SPLIT_LARGE_MESHES = 1 << 10;
        const OPTIMIZE_VERTEX_CACHE = 1 << 11;
        const GENERATE_BOUNDS = 1 << 12;
        /// Reflects V unless space conversion specifies a target UV origin.
        const FLIP_UVS = 1 << 13;
        const BAKE_TEXTURE_TRANSFORMS = 1 << 14;
        const SPLIT_BY_BONE_COUNT = 1 << 15;
        const REMOVE_REDUNDANT_MATERIALS = 1 << 16;
        const OPTIMIZE_GRAPH = 1 << 17;
        const OPTIMIZE_MESHES = 1 << 18;
    }
}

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

/// Executes flagged passes in dependency order, then runs explicitly appended passes in order.
#[derive(Default)]
pub struct Pipeline {
    flags: PostProcessFlags,
    target_space: Option<SceneSpace>,
    normals: GenerateNormals,
    bone_weights: LimitBoneWeights,
    bone_count: SplitByBoneCount,
    split_meshes: SplitLargeMeshes,
    passes: Vec<Box<dyn PostProcessPass>>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self::default()
    }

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

    pub fn with(mut self, pass: impl PostProcessPass + 'static) -> Self {
        self.passes.push(Box::new(pass));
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

    /// Enables smooth normal generation at the given crease angle, in radians.
    pub fn with_normal_angle(mut self, radians: f32) -> Self {
        self.normals.mode = NormalMode::Smooth {
            max_angle_radians: radians,
        };
        self.flags.insert(PostProcessFlags::GENERATE_NORMALS);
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

    /// Adds coordinate conversion to the flagged passes.
    pub fn with_target_space(mut self, target_space: SceneSpace) -> Self {
        self.target_space = Some(target_space);
        self.flags.insert(PostProcessFlags::CONVERT_SPACE);
        self
    }

    pub fn realtime_fast() -> Self {
        Self::from_flags(
            PostProcessFlags::TRIANGULATE
                | PostProcessFlags::GENERATE_NORMALS
                | PostProcessFlags::UNIFY_AND_JOIN_VERTICES,
        )
    }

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
    /// Invalid flagged pass options and space mappings are rejected before editing the scene.
    pub fn run(&self, scene: &mut Scene) -> Result<Vec<PostProcessDiagnostic>, PostProcessError> {
        let mut context = PassContext::default();
        self.run_with(scene, &mut context)?;
        Ok(context.into_diagnostics())
    }

    pub fn run_with(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        type Flags = PostProcessFlags;
        context.check_cancelled()?;
        if self.flags.contains(Flags::GENERATE_NORMALS) {
            self.normals.validate_options()?;
        }
        if self.flags.contains(Flags::LIMIT_BONE_WEIGHTS) {
            self.bone_weights.validate_options()?;
        }
        if self.flags.contains(Flags::SPLIT_LARGE_MESHES) {
            self.split_meshes.validate_options()?;
        }
        if self.flags.contains(Flags::SPLIT_BY_BONE_COUNT) {
            self.bone_count.validate_options()?;
        }

        let target = self
            .flags
            .contains(Flags::CONVERT_SPACE)
            .then(|| self.target_space.unwrap_or(SceneSpace::WGPU));
        let conversion = target.map(ConvertSpace::new);
        let triangulate_before_conversion = self.flags.contains(Flags::TRIANGULATE)
            && conversion
                .as_ref()
                .is_some_and(|pass| pass.changes_front_winding(scene.space));
        if let Some(pass) = conversion {
            if triangulate_before_conversion {
                pass.validate_mapping(scene.space)?;
                apply(&Triangulate, scene, context)?;
            }
            apply(&pass, scene, context)?;
        }
        if self.flags.contains(Flags::FLIP_UVS) {
            if target.is_some_and(|space| space.uv_origin.is_some()) {
                context.warn(
                    FlipUVs.name(),
                    "skipped UV flip in favor of the target UV origin",
                );
            } else {
                apply(&FlipUVs, scene, context)?;
            }
        }
        if self.flags.contains(Flags::PRE_TRANSFORM_VERTICES) {
            apply(&PreTransformVertices, scene, context)?;
        }
        if self.flags.contains(Flags::TRIANGULATE) && !triangulate_before_conversion {
            apply(&Triangulate, scene, context)?;
        }

        let mesh_optimization = OptimizeMeshes {
            max_vertices: self
                .flags
                .contains(Flags::SPLIT_LARGE_MESHES)
                .then_some(self.split_meshes.max_vertices),
        };
        let tangent_generation = GenerateTangents::default();
        let tangents: &dyn PostProcessPass = if self.flags.contains(Flags::BAKE_TEXTURE_TRANSFORMS)
        {
            &GenerateBakedTextureTangents
        } else {
            &tangent_generation
        };
        let steps: [(Flags, &dyn PostProcessPass); 15] = [
            (Flags::REMOVE_DEGENERATES, &RemoveDegenerates),
            (Flags::SANITIZE_INVALID_DATA, &SanitizeInvalidData),
            (Flags::FIX_INFACING_NORMALS, &FixInfacingNormals),
            (Flags::GENERATE_NORMALS, &self.normals),
            (Flags::BAKE_TEXTURE_TRANSFORMS, &BakeTextureTransforms),
            (Flags::GENERATE_TANGENTS, tangents),
            (Flags::UNIFY_AND_JOIN_VERTICES, &UnifyAndJoinVertices),
            (Flags::LIMIT_BONE_WEIGHTS, &self.bone_weights),
            (Flags::SPLIT_BY_BONE_COUNT, &self.bone_count),
            (Flags::SPLIT_LARGE_MESHES, &self.split_meshes),
            (
                Flags::REMOVE_REDUNDANT_MATERIALS,
                &RemoveRedundantMaterials::default(),
            ),
            (Flags::OPTIMIZE_GRAPH, &OptimizeGraph::default()),
            (Flags::OPTIMIZE_MESHES, &mesh_optimization),
            (Flags::OPTIMIZE_VERTEX_CACHE, &OptimizeVertexCache),
            (Flags::GENERATE_BOUNDS, &GenerateBounds),
        ];
        for (flag, pass) in steps {
            if self.flags.contains(flag) {
                apply(pass, scene, context)?;
            }
        }
        for pass in &self.passes {
            apply(pass.as_ref(), scene, context)?;
        }
        context.check_cancelled()?;
        scene.validate()?;
        Ok(())
    }
}

fn apply(
    pass: &dyn PostProcessPass,
    scene: &mut Scene,
    context: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    context.check_cancelled()?;
    #[cfg(feature = "tracing")]
    let _span = tracing::debug_span!("prepare scene", pass = pass.name()).entered();
    pass.run(scene, context)
}
