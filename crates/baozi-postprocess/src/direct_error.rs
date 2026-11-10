use std::fmt;

use baozi_core::{SceneLookupError, TopologyKind};
use baozi_operation::{
    ControlCause, PhysicalStorageAccount, PublishedStoreFallbackOutput, StoreRuntimeError,
};
use thiserror::Error;

use crate::error::project_control_cause;
use crate::{PostProcessControlCause, PostProcessResourceEvidence, TriangulationIssue};

/// Why one direct triangulation could not publish an output.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum TriangulationCause {
    #[error("the target primitive could not be looked up: {source}")]
    Target {
        #[source]
        source: SceneLookupError,
    },
    #[error("triangulation does not support {topology:?} topology")]
    UnsupportedTopology { topology: TopologyKind },
    #[error("the validated primitive has no supported vertex POSITION stream")]
    Positions,
    #[error("polygon {face} cannot be triangulated: {issue:?}")]
    Polygon {
        face: u32,
        issue: TriangulationIssue,
    },
    #[error("triangulation size or work bound overflowed")]
    SizeOverflow,
    #[error("triangulation stopped: {cause}")]
    Control {
        #[source]
        cause: PostProcessControlCause,
    },
    #[error("operation control stopped final publication")]
    FinalControl,
    #[error("triangulation storage or work admission failed: {source}")]
    Runtime {
        #[source]
        source: StoreRuntimeError,
    },
    #[error("the core rejected the geometry edit; detail unavailable")]
    CoreRejected,
    #[error("Scene-edit {resource} value {actual} exceeds limit {maximum} ({unit})")]
    Limit {
        resource: &'static str,
        unit: crate::SceneEditLimitUnit,
        actual: u64,
        maximum: u64,
    },
    #[error("the Scene edit target is not valid for the input generation")]
    CompileInvalidTarget,
    #[error("the validated Scene semantic view could not be read")]
    CompileSemanticRead,
    #[error("the validated Scene cannot support the requested edit")]
    CompileInvalidSource,
    #[error("the Scene edit shape exceeded its checked bounds")]
    CompileSizeOverflow,
    #[error("normal replacement invalidates a dependent tangent")]
    TangentDependency,
    #[error("the geometry edit would narrow its {semantic:?} precision dependency")]
    PrecisionLoss {
        semantic: baozi_core::AttributeSemanticKind,
    },
    #[error("the geometry edit would invalidate authored {semantic:?} morph deltas")]
    MorphDependency {
        semantic: baozi_core::MorphDeltaSemantic,
    },
    #[error("scene conversion cannot preserve a present semantic: {issue}")]
    Space {
        #[source]
        issue: crate::SpaceConversionIssue,
    },
    #[error("central validation rejected the geometry edit: {source}")]
    CentralValidation {
        #[source]
        source: baozi_operation::StoreWorkError,
    },
    #[error("the geometry edit could not publish its final generation; detail unavailable")]
    Publication,
    #[error("geometry edit publication failed: {class:?}, code {code}; further detail unavailable")]
    PublicationRejected {
        class: baozi_operation::StorePreparationFailureClass,
        code: u32,
    },
    #[error("Scene generation admission was exhausted (code {code})")]
    GenerationExhausted { code: u32 },
}

impl From<StoreRuntimeError> for TriangulationCause {
    fn from(source: StoreRuntimeError) -> Self {
        match source {
            StoreRuntimeError::Control(cause) => Self::control(cause),
            source => Self::Runtime { source },
        }
    }
}

impl TriangulationCause {
    pub(crate) fn control(cause: ControlCause) -> Self {
        Self::Control {
            cause: project_control_cause(cause),
        }
    }
}

pub(crate) enum FailureOwner {
    None,
    Fallback {
        _owner: PublishedStoreFallbackOutput,
        _terminal_account: PhysicalStorageAccount,
    },
}

/// A typed direct-operation error and the actual published terminal evidence, when available.
///
/// Startup and fatal containment have no fabricated ordinary terminal resource snapshot.
/// Invocation failures are returned by the outer run boundary with their original owner.
pub struct TriangulationFailure {
    cause: TriangulationCause,
    resources: Option<PostProcessResourceEvidence>,
    _owner: FailureOwner,
}

impl TriangulationFailure {
    pub(crate) const fn new(cause: TriangulationCause) -> Self {
        Self {
            cause,
            resources: None,
            _owner: FailureOwner::None,
        }
    }

    pub(crate) fn terminal(
        cause: TriangulationCause,
        resources: PostProcessResourceEvidence,
        owner: FailureOwner,
    ) -> Self {
        Self {
            cause,
            resources: Some(resources),
            _owner: owner,
        }
    }

    /// Returns the primary rejection or exact containment cause.
    pub const fn cause(&self) -> &TriangulationCause {
        &self.cause
    }

    /// Returns real terminal resource evidence; absent for startup failure and fatal containment.
    pub const fn resources(&self) -> Option<&PostProcessResourceEvidence> {
        self.resources.as_ref()
    }
}

impl fmt::Debug for TriangulationFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TriangulationFailure")
            .field("cause", &self.cause)
            .field("resources", &self.resources)
            .finish_non_exhaustive()
    }
}

impl fmt::Display for TriangulationFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause.fmt(formatter)
    }
}

impl std::error::Error for TriangulationFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

impl From<crate::scene_edit::EditSemanticFailure> for TriangulationFailure {
    fn from(failure: crate::scene_edit::EditSemanticFailure) -> Self {
        use crate::scene_edit::EditCause;
        let cause = match failure.cause {
            EditCause::Runtime { source } => TriangulationCause::Runtime { source },
            EditCause::Control { cause } => TriangulationCause::Control { cause },
            EditCause::FinalControl => TriangulationCause::FinalControl,
            EditCause::TangentDependency => TriangulationCause::TangentDependency,
            EditCause::Limit {
                resource,
                unit,
                actual,
                maximum,
            } => TriangulationCause::Limit {
                resource,
                unit,
                actual,
                maximum,
            },
            EditCause::CompileInvalidTarget => TriangulationCause::CompileInvalidTarget,
            EditCause::CompileSemanticRead => TriangulationCause::CompileSemanticRead,
            EditCause::CompileInvalidSource => TriangulationCause::CompileInvalidSource,
            EditCause::CompileSizeOverflow => TriangulationCause::CompileSizeOverflow,
            EditCause::PrecisionLoss { semantic } => TriangulationCause::PrecisionLoss { semantic },
            EditCause::MorphDependency { semantic } => {
                TriangulationCause::MorphDependency { semantic }
            }
            EditCause::SpaceIssue { issue } => TriangulationCause::Space { issue },
            EditCause::CentralValidation { source } => {
                TriangulationCause::CentralValidation { source }
            }
            EditCause::Publication => TriangulationCause::Publication,
            EditCause::PublicationRejected { class, code } => {
                TriangulationCause::PublicationRejected { class, code }
            }
            EditCause::GenerationExhausted { code } => {
                TriangulationCause::GenerationExhausted { code }
            }
        };
        Self {
            cause,
            resources: failure.resources,
            _owner: failure.owner,
        }
    }
}
