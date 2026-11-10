use std::fmt;

use baozi_core::SourceSpaceError;
use baozi_operation::StoreRuntimeError;
use thiserror::Error;

use super::SpaceConversionIssue;
use crate::direct_error::FailureOwner;
use crate::{PostProcessControlCause, PostProcessResourceEvidence};

/// Why a complete Scene conversion could not publish.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SpaceConversionCause {
    #[error("source conventions cannot define the conversion: {source}")]
    Source {
        #[source]
        source: SourceSpaceError,
    },
    #[error("scene conversion cannot preserve a present semantic: {issue}")]
    Issue {
        #[source]
        issue: SpaceConversionIssue,
    },
    #[error("scene conversion storage or work admission failed: {source}")]
    Runtime {
        #[source]
        source: StoreRuntimeError,
    },
    #[error("scene conversion stopped: {cause}")]
    Control {
        #[source]
        cause: PostProcessControlCause,
    },
    #[error("operation control stopped final publication")]
    FinalControl,
    #[error("the core rejected the Scene edit; detail unavailable")]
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
    #[error("the Scene edit would narrow its {semantic:?} precision dependency")]
    PrecisionLoss {
        semantic: baozi_core::AttributeSemanticKind,
    },
    #[error("the Scene edit would invalidate authored {semantic:?} morph deltas")]
    MorphDependency {
        semantic: baozi_core::MorphDeltaSemantic,
    },
    #[error("central validation rejected the Scene edit: {source}")]
    CentralValidation {
        #[source]
        source: baozi_operation::StoreWorkError,
    },
    #[error("the Scene edit could not publish its final generation; detail unavailable")]
    Publication,
    #[error("Scene edit publication failed: {class:?}, code {code}; further detail unavailable")]
    PublicationRejected {
        class: baozi_operation::StorePreparationFailureClass,
        code: u32,
    },
    #[error("Scene generation admission was exhausted (code {code})")]
    GenerationExhausted { code: u32 },
}

impl From<StoreRuntimeError> for SpaceConversionCause {
    fn from(source: StoreRuntimeError) -> Self {
        match source {
            StoreRuntimeError::Control(cause) => Self::Control {
                cause: crate::error::project_control_cause(cause),
            },
            source => Self::Runtime { source },
        }
    }
}

/// Typed failure and the actual retained terminal evidence, when startup and cleanup permit it.
///
/// Invocation failures are returned by the outer run boundary with their original owner.
pub struct SpaceConversionFailure {
    cause: SpaceConversionCause,
    resources: Option<PostProcessResourceEvidence>,
    _owner: FailureOwner,
}

impl SpaceConversionFailure {
    pub(crate) const fn new(cause: SpaceConversionCause) -> Self {
        Self {
            cause,
            resources: None,
            _owner: FailureOwner::None,
        }
    }
    pub(crate) fn terminal(
        cause: SpaceConversionCause,
        resources: PostProcessResourceEvidence,
        owner: FailureOwner,
    ) -> Self {
        Self {
            cause,
            resources: Some(resources),
            _owner: owner,
        }
    }
    pub const fn cause(&self) -> &SpaceConversionCause {
        &self.cause
    }
    pub const fn resources(&self) -> Option<&PostProcessResourceEvidence> {
        self.resources.as_ref()
    }
}

impl From<crate::scene_edit::EditSemanticFailure> for SpaceConversionFailure {
    fn from(failure: crate::scene_edit::EditSemanticFailure) -> Self {
        use crate::scene_edit::EditCause;
        let cause = match failure.cause {
            EditCause::Runtime { source } => SpaceConversionCause::Runtime { source },
            EditCause::Control { cause } => SpaceConversionCause::Control { cause },
            EditCause::FinalControl => SpaceConversionCause::FinalControl,
            EditCause::TangentDependency => SpaceConversionCause::TangentDependency,
            EditCause::Limit {
                resource,
                unit,
                actual,
                maximum,
            } => SpaceConversionCause::Limit {
                resource,
                unit,
                actual,
                maximum,
            },
            EditCause::CompileInvalidTarget => SpaceConversionCause::CompileInvalidTarget,
            EditCause::CompileSemanticRead => SpaceConversionCause::CompileSemanticRead,
            EditCause::CompileInvalidSource => SpaceConversionCause::CompileInvalidSource,
            EditCause::CompileSizeOverflow => SpaceConversionCause::CompileSizeOverflow,
            EditCause::PrecisionLoss { semantic } => {
                SpaceConversionCause::PrecisionLoss { semantic }
            }
            EditCause::MorphDependency { semantic } => {
                SpaceConversionCause::MorphDependency { semantic }
            }
            EditCause::SpaceIssue { issue } => SpaceConversionCause::Issue { issue },
            EditCause::CentralValidation { source } => {
                SpaceConversionCause::CentralValidation { source }
            }
            EditCause::Publication => SpaceConversionCause::Publication,
            EditCause::PublicationRejected { class, code } => {
                SpaceConversionCause::PublicationRejected { class, code }
            }
            EditCause::GenerationExhausted { code } => {
                SpaceConversionCause::GenerationExhausted { code }
            }
        };
        Self {
            cause,
            resources: failure.resources,
            _owner: failure.owner,
        }
    }
}

impl fmt::Debug for SpaceConversionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SpaceConversionFailure")
            .field("cause", &self.cause)
            .field("resources", &self.resources)
            .finish_non_exhaustive()
    }
}
impl fmt::Display for SpaceConversionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause.fmt(formatter)
    }
}
impl std::error::Error for SpaceConversionFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}
