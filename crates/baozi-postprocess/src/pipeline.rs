use baozi_core::{Scene, SceneSpace};

use crate::{
    ConvertSpace, FixInfacingNormals, FlipUVs, GenerateBounds, GenerateNormals, GenerateTangents,
    LimitBoneWeights, OptimizeVertexCache, PassContext, PostProcessDiagnostic, PostProcessError,
    PreTransformVertices, RemoveDegenerates, SanitizeInvalidData, SplitLargeMeshes, Triangulate,
    UnifyAndJoinVertices,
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
        const FLIP_UVS = 1 << 13;
    }
}

/// Executes flagged passes in dependency order, then runs explicitly appended passes in order.
#[derive(Default)]
pub struct Pipeline {
    flags: PostProcessFlags,
    target_space: Option<SceneSpace>,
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

    pub fn with(mut self, pass: impl PostProcessPass + 'static) -> Self {
        self.passes.push(Box::new(pass));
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
                | PostProcessFlags::SPLIT_LARGE_MESHES
                | PostProcessFlags::OPTIMIZE_VERTEX_CACHE,
        )
    }

    /// Runs the pipeline on structurally valid geometry and returns any diagnostics.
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
        let conversion = self
            .flags
            .contains(Flags::CONVERT_SPACE)
            .then(|| ConvertSpace::new(self.target_space.unwrap_or(SceneSpace::WGPU)));
        let triangulate_before_conversion = self.flags.contains(Flags::TRIANGULATE)
            && conversion
                .as_ref()
                .is_some_and(|pass| pass.changes_front_winding(scene.space));
        if triangulate_before_conversion {
            apply(&Triangulate, scene, context)?;
        }
        if let Some(pass) = conversion {
            apply(&pass, scene, context)?;
        }
        if self.flags.contains(Flags::FLIP_UVS) {
            apply(&FlipUVs, scene, context)?;
        }
        if self.flags.contains(Flags::PRE_TRANSFORM_VERTICES) {
            apply(&PreTransformVertices, scene, context)?;
        }
        if self.flags.contains(Flags::TRIANGULATE) && !triangulate_before_conversion {
            apply(&Triangulate, scene, context)?;
        }

        let steps: [(Flags, &dyn PostProcessPass); 10] = [
            (Flags::REMOVE_DEGENERATES, &RemoveDegenerates),
            (Flags::SANITIZE_INVALID_DATA, &SanitizeInvalidData),
            (Flags::FIX_INFACING_NORMALS, &FixInfacingNormals),
            (Flags::GENERATE_NORMALS, &GenerateNormals::default()),
            (Flags::GENERATE_TANGENTS, &GenerateTangents::default()),
            (Flags::UNIFY_AND_JOIN_VERTICES, &UnifyAndJoinVertices),
            (Flags::LIMIT_BONE_WEIGHTS, &LimitBoneWeights::default()),
            (Flags::SPLIT_LARGE_MESHES, &SplitLargeMeshes::default()),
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
