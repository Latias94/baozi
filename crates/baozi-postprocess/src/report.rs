use baozi_core::{PrimitiveId, SceneGenerationId, ValidatedScene};

use crate::{
    GeometryPreparationReport, NormalOptions, PostProcessResourceEvidence, SpaceConversionOptions,
    SpaceConversionReport, TangentOptions,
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

impl std::fmt::Display for PostProcessOperation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Triangulate { .. } => "triangulation",
            Self::GenerateNormals { .. } => "normal generation",
            Self::GenerateTangents { .. } => "tangent generation",
            Self::PrepareTriangles { .. } => "triangle preparation",
            Self::ConvertSpace { .. } => "scene space conversion",
        })
    }
}

impl PostProcessOperation {
    pub(crate) const fn input_generation(self) -> SceneGenerationId {
        match self {
            Self::Triangulate { target }
            | Self::GenerateNormals { target, .. }
            | Self::GenerateTangents { target, .. } => target.generation(),
            Self::ConvertSpace {
                input_generation, ..
            }
            | Self::PrepareTriangles {
                input_generation, ..
            } => input_generation,
        }
    }
}

/// The successful disposition of one direct post-process invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PostProcessRunDisposition {
    /// The operation required no canonical write and preserved the caller's Scene.
    Unchanged,
    /// A checked replacement and its operation evidence were published together.
    Changed,
}

/// Immutable evidence for one direct operation.
#[derive(Debug)]
pub struct PostProcessReport {
    operation: PostProcessOperation,
    output_generation: SceneGenerationId,
    resources: PostProcessResourceEvidence,
    result: PostProcessOutcome,
}

/// The actual owned effects of a successful operation.
#[derive(Debug)]
pub enum PostProcessOutcome {
    /// No canonical write occurred; input and output generations are equal.
    Unchanged,
    /// Actual field effects and topology correspondence.
    Geometry(GeometryPreparationReport),
    /// Effective source/target space declarations and conversion effects.
    SpaceConversion(SpaceConversionReport),
}

impl PostProcessReport {
    pub(crate) fn geometry(
        operation: PostProcessOperation,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        effects: Option<GeometryPreparationReport>,
    ) -> Self {
        Self {
            operation,
            output_generation,
            resources,
            result: effects.map_or(PostProcessOutcome::Unchanged, PostProcessOutcome::Geometry),
        }
    }

    pub(crate) fn space_conversion(
        operation: PostProcessOperation,
        output_generation: SceneGenerationId,
        resources: PostProcessResourceEvidence,
        effects: Option<SpaceConversionReport>,
    ) -> Self {
        Self {
            operation,
            output_generation,
            resources,
            result: effects.map_or(
                PostProcessOutcome::Unchanged,
                PostProcessOutcome::SpaceConversion,
            ),
        }
    }

    /// Borrows actual effects, independently of which operation requested them.
    pub const fn outcome(&self) -> &PostProcessOutcome {
        &self.result
    }

    /// Returns whether the operation preserved the input or published a replacement.
    pub const fn disposition(&self) -> PostProcessRunDisposition {
        match self.result {
            PostProcessOutcome::Unchanged => PostProcessRunDisposition::Unchanged,
            _ => PostProcessRunDisposition::Changed,
        }
    }

    /// Returns the concrete operation and its input target.
    pub const fn operation(&self) -> PostProcessOperation {
        self.operation
    }

    /// Returns the generation of the input target evaluated by this invocation.
    pub const fn input_generation(&self) -> SceneGenerationId {
        self.operation.input_generation()
    }

    /// Returns the generation of the caller's Scene after the successful operation.
    pub const fn output_generation(&self) -> SceneGenerationId {
        self.output_generation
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
