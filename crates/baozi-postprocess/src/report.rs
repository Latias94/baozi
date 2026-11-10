use std::fmt;

use baozi_core::{PrimitiveId, SceneGenerationId, ValidatedScene};

use crate::{
    NormalGenerationReport, NormalOptions, PostProcessResourceEvidence, SpaceConversionOptions,
    SpaceConversionReport, TangentGenerationReport, TangentOptions, TriangulationRemap,
};

/// The concrete operation evaluated against an input Scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PostProcessOperation {
    /// Triangulate one generation-qualified input primitive.
    Triangulate { target: PrimitiveId },
    /// Generate a normal field with explicit authored-field treatment.
    GenerateNormals {
        target: PrimitiveId,
        options: NormalOptions,
    },
    /// Generate one corner tangent field from explicitly selected normal and UV fields.
    GenerateTangents {
        target: PrimitiveId,
        options: TangentOptions,
    },
    PrepareTriangles {
        input_generation: SceneGenerationId,
        options: crate::TrianglePreparationOptions,
    },
    /// Convert the complete input Scene using explicit spatial declarations.
    ConvertSpace {
        input_generation: SceneGenerationId,
        options: SpaceConversionOptions,
    },
}

/// The successful disposition of one direct post-process invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PostProcessRunDisposition {
    /// The operation required no canonical write and returned the original Scene.
    Unchanged,
    /// A centrally validated replacement and its operation evidence were published together.
    Changed,
}

/// Immutable evidence for one direct operation.
#[derive(Debug)]
pub struct PostProcessReport {
    operation: PostProcessOperation,
    output_generation: SceneGenerationId,
    resources: PostProcessResourceEvidence,
    result: OperationResult,
}

#[derive(Debug)]
enum OperationResult {
    Unchanged,
    Triangulation(TriangulationRemap),
    Normals(NormalGenerationReport),
    Tangents(TangentGenerationReport),
    SpaceConversion(SpaceConversionReport),
    Preparation(crate::GeometryPreparationReport),
}

impl PostProcessReport {
    pub(crate) fn preparation(
        input_generation: SceneGenerationId,
        options: crate::TrianglePreparationOptions,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        effects: Option<crate::GeometryPreparationReport>,
    ) -> Self {
        Self {
            operation: PostProcessOperation::PrepareTriangles {
                input_generation,
                options,
            },
            output_generation,
            resources,
            result: effects.map_or(OperationResult::Unchanged, OperationResult::Preparation),
        }
    }
    pub const fn geometry_preparation(&self) -> Option<&crate::GeometryPreparationReport> {
        match &self.result {
            OperationResult::Preparation(r) => Some(r),
            OperationResult::Triangulation(r) => Some(r.preparation()),
            OperationResult::Normals(r) => Some(r.preparation()),
            OperationResult::Tangents(r) => Some(r.preparation()),
            _ => None,
        }
    }
    pub(crate) fn normal_preparation(
        target: PrimitiveId,
        options: NormalOptions,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        preparation: crate::GeometryPreparationReport,
    ) -> Self {
        Self {
            operation: PostProcessOperation::GenerateNormals { target, options },
            output_generation,
            resources,
            result: OperationResult::Preparation(preparation),
        }
    }

    pub(crate) fn space_conversion(
        input_generation: SceneGenerationId,
        options: SpaceConversionOptions,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        effects: Option<SpaceConversionReport>,
    ) -> Self {
        Self {
            operation: PostProcessOperation::ConvertSpace {
                input_generation,
                options,
            },
            output_generation,
            resources,
            result: effects.map_or(OperationResult::Unchanged, OperationResult::SpaceConversion),
        }
    }

    /// Returns retained source/target declarations and winding effects for a changed conversion.
    pub const fn space_conversion_effects(&self) -> Option<&SpaceConversionReport> {
        match &self.result {
            OperationResult::SpaceConversion(report) => Some(report),
            _ => None,
        }
    }

    pub(crate) fn triangulation(
        target: PrimitiveId,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        remap: Option<TriangulationRemap>,
    ) -> Self {
        Self {
            operation: PostProcessOperation::Triangulate { target },
            output_generation,
            resources,
            result: match remap {
                Some(remap) => OperationResult::Triangulation(remap),
                None => OperationResult::Unchanged,
            },
        }
    }

    pub(crate) fn normals(
        target: PrimitiveId,
        options: NormalOptions,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        normal: Option<NormalGenerationReport>,
    ) -> Self {
        Self {
            operation: PostProcessOperation::GenerateNormals { target, options },
            output_generation,
            resources,
            result: match normal {
                Some(report) => OperationResult::Normals(report),
                None => OperationResult::Unchanged,
            },
        }
    }

    /// Returns the published normal-field and explicit source-loss evidence for a changed operation.
    pub const fn normal_generation(&self) -> Option<&NormalGenerationReport> {
        match &self.result {
            OperationResult::Normals(report) => Some(report),
            _ => None,
        }
    }

    pub(crate) fn tangents(
        target: PrimitiveId,
        options: TangentOptions,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        tangent: Option<TangentGenerationReport>,
    ) -> Self {
        Self {
            operation: PostProcessOperation::GenerateTangents { target, options },
            output_generation,
            resources,
            result: tangent.map_or(OperationResult::Unchanged, OperationResult::Tangents),
        }
    }

    /// Returns the generated tangent attribute and explicit authored-field replacement evidence.
    pub const fn tangent_generation(&self) -> Option<&TangentGenerationReport> {
        match &self.result {
            OperationResult::Tangents(report) => Some(report),
            _ => None,
        }
    }

    /// Returns whether the operation preserved the input or published a replacement.
    pub const fn disposition(&self) -> PostProcessRunDisposition {
        match self.result {
            OperationResult::Unchanged => PostProcessRunDisposition::Unchanged,
            _ => PostProcessRunDisposition::Changed,
        }
    }

    /// Returns the concrete operation and its input target.
    pub const fn operation(&self) -> PostProcessOperation {
        self.operation
    }

    /// Returns the generation of the input target evaluated by this invocation.
    pub const fn input_generation(&self) -> SceneGenerationId {
        match self.operation {
            PostProcessOperation::Triangulate { target }
            | PostProcessOperation::GenerateNormals { target, .. }
            | PostProcessOperation::GenerateTangents { target, .. } => target.generation(),
            PostProcessOperation::ConvertSpace {
                input_generation, ..
            }
            | PostProcessOperation::PrepareTriangles {
                input_generation, ..
            } => input_generation,
        }
    }

    /// Returns the generation owned by the successful result.
    pub const fn output_generation(&self) -> SceneGenerationId {
        self.output_generation
    }

    /// Returns the actual retained Corner/Face relation for a changed triangulation.
    pub const fn triangulation_remap(&self) -> Option<&TriangulationRemap> {
        match &self.result {
            OperationResult::Triangulation(remap) => Some(remap),
            _ => None,
        }
    }

    /// Returns whether the report is generation-bound to the provided Scene.
    pub fn matches_scene(&self, scene: &ValidatedScene) -> bool {
        self.output_generation == scene.generation()
    }

    /// Returns bounded resource evidence without exposing ledger keys or phases.
    pub const fn resources(&self) -> &PostProcessResourceEvidence {
        &self.resources
    }
}

/// The complete successful result of one direct operation.
#[must_use = "the post-process success carries the preserved or newly published Scene"]
pub struct PostProcessRunOutcome {
    scene: ValidatedScene,
    report: PostProcessReport,
}

impl PostProcessRunOutcome {
    pub(crate) const fn new(scene: ValidatedScene, report: PostProcessReport) -> Self {
        Self { scene, report }
    }

    /// Returns the successful disposition.
    pub const fn disposition(&self) -> PostProcessRunDisposition {
        self.report.disposition()
    }

    /// Returns the preserved input or newly published Scene.
    pub const fn scene(&self) -> &ValidatedScene {
        &self.scene
    }

    /// Returns immutable invocation evidence.
    pub const fn report(&self) -> &PostProcessReport {
        &self.report
    }

    /// Consumes the success into the Scene owner and invocation report.
    #[inline(always)]
    pub fn into_parts(self) -> (ValidatedScene, PostProcessReport) {
        (self.scene, self.report)
    }
}

impl fmt::Debug for PostProcessRunOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PostProcessRunOutcome")
            .field("scene_generation", &self.scene.generation())
            .field(
                "scene_canonical_block_count",
                &self.scene.canonical_block_count(),
            )
            .field("report", &self.report)
            .finish()
    }
}
