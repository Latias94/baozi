use baozi_core::{
    AttributeSemanticKind, MorphDeltaSemantic, PrimitiveId, SceneLookupError, SourceSpaceError,
    TopologyKind,
};
use baozi_operation::{ControlCause, StorePreparationFailureClass, StoreRuntimeError};
use thiserror::Error;

pub use baozi_core::__scene_integration::integration::SceneEditCompileError;

use crate::{
    NormalIssue, PostProcessDimension, PostProcessInvocationFailure, PostProcessOperation,
    PostProcessResourceEvidence, SceneEditLimitUnit, SpaceConversionIssue, TangentIssue,
    TriangulationIssue,
};

/// The original cause of a rejected post-process request.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PostProcessCause {
    #[error("the target primitive could not be looked up: {0}")]
    Target(#[source] SceneLookupError),
    #[error("the selected primitive appears more than once")]
    DuplicateTarget,
    #[error("the selected primitive has unsupported topology: {0:?}")]
    UnsupportedTopology(TopologyKind),
    #[error("the validated primitive has no supported vertex POSITION stream")]
    Positions,
    #[error("the validated primitive has no supported Face smoothing-group stream")]
    SmoothingGroups,
    #[error("the selected NORMAL domain is absent or unsupported")]
    NormalField,
    #[error(
        "primitive {primitive:?} has {count} eligible NORMAL streams; select a domain explicitly"
    )]
    AmbiguousNormalField {
        primitive: PrimitiveId,
        count: usize,
    },
    #[error("the selected TEXCOORD set/domain is absent or unsupported")]
    UvField,
    #[error("tangent generation does not support the selected domains")]
    UnsupportedTangentDomain,
    #[error("normal generation cannot choose among multiple NORMAL domains")]
    MultipleNormalFields,
    #[error("tangent generation cannot choose among multiple TANGENT domains")]
    MultipleTangentFields,
    #[error("the Scene front-face declaration is unknown and requires an explicit assumption")]
    UnknownFrontFace,
    #[error("preserving a tangent invalidated by normal replacement requires an explicit policy")]
    InvalidatedTangent,
    #[error("polygon {face} cannot be triangulated: {issue:?}")]
    Polygon {
        face: u32,
        issue: TriangulationIssue,
    },
    #[error("normal generation failed: {0:?}")]
    Normal(NormalIssue),
    #[error("tangent generation failed: {0:?}")]
    Tangent(TangentIssue),
    #[error(
        "tangent generation failed for {primitive:?} at source corner {source_corner} (output corner {output_corner}): {issue:?}"
    )]
    TangentCorner {
        primitive: PrimitiveId,
        source_corner: usize,
        output_corner: usize,
        issue: TangentIssue,
    },
    #[error("the geometry edit size exceeds its representable range")]
    SizeOverflow,
    #[error("operation control stopped the edit: {0}")]
    Control(#[source] ControlCause),
    #[error("the edit was interrupted: {0}")]
    Runtime(#[source] StoreRuntimeError<PostProcessDimension>),
    #[error("Scene-edit {resource} value {actual} exceeds limit {maximum} ({unit})")]
    Limit {
        resource: &'static str,
        unit: SceneEditLimitUnit,
        actual: u64,
        maximum: u64,
    },
    #[error("the Scene edit could not be constructed: {0}")]
    Compile(#[from] SceneEditCompileError),
    #[error("the edit would narrow the {0:?} dependency")]
    PrecisionLoss(AttributeSemanticKind),
    #[error("the edit would invalidate authored {0:?} morph deltas")]
    MorphDependency(MorphDeltaSemantic),
    #[error("scene conversion cannot preserve a present semantic: {0}")]
    Space(#[source] SpaceConversionIssue),
    #[error("source conventions cannot define the conversion: {0}")]
    SourceSpace(#[source] SourceSpaceError),
    #[error("Scene edit publication failed: {class:?}, code {code}; further detail unavailable")]
    PublicationRejected {
        class: StorePreparationFailureClass,
        code: u32,
    },
    #[error("Scene generation admission was exhausted (code {code})")]
    GenerationExhausted { code: u32 },
}

impl From<StoreRuntimeError<PostProcessDimension>> for PostProcessCause {
    fn from(cause: StoreRuntimeError<PostProcessDimension>) -> Self {
        match cause {
            StoreRuntimeError::Control(cause) => Self::Control(cause),
            cause => Self::Runtime(cause),
        }
    }
}

/// A failed post-process invocation. The caller still owns its original Scene.
#[derive(Debug, Error)]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "the failure owns terminal evidence inline without allocating on the rejection path"
)]
pub enum PostProcessRunError {
    /// The request was rejected and carries its observed work and resource usage.
    #[error("{operation} failed: {cause}")]
    Rejected {
        operation: PostProcessOperation,
        #[source]
        cause: PostProcessCause,
        resources: PostProcessResourceEvidence,
    },
    /// Startup or finalization failed before producing qualified terminal resource usage.
    #[error("{operation} invocation failed: {failure}")]
    Invocation {
        operation: PostProcessOperation,
        #[source]
        failure: PostProcessInvocationFailure,
    },
}

impl PostProcessRunError {
    /// Returns the operation kind and its input generation or exact primitive target.
    pub const fn operation(&self) -> PostProcessOperation {
        match self {
            Self::Rejected { operation, .. } | Self::Invocation { operation, .. } => *operation,
        }
    }
}
