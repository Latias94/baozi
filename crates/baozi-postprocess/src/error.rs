use baozi_operation::{CancellationOrigin, ControlCause};
use thiserror::Error;

/// Identifies the mechanism that requested post-process cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostProcessCancellationOrigin {
    /// The configured cancellation token was triggered.
    Signal,
    /// A progress observer requested cancellation.
    Observer,
}

/// A post-process-owned projection of cooperative control failure.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PostProcessControlCause {
    /// Cooperative cancellation was observed.
    #[error("post-process operation was cancelled")]
    Cancelled {
        /// The mechanism that requested cancellation.
        origin: PostProcessCancellationOrigin,
    },

    /// The configured deadline elapsed.
    #[error("post-process operation deadline elapsed")]
    DeadlineExceeded,

    /// A host-provided control extension failed while being polled.
    #[error("post-process control extension failed")]
    ExtensionFailed,

    /// Progress reporting violated its monotonic contract.
    #[error("post-process progress contract was violated")]
    ProgressContract,

    /// Bounded progress evidence could not be retained.
    #[error("post-process progress evidence could not be retained")]
    EvidenceUnavailable,

    /// The shared runtime reported an unrecognized fail-closed control cause.
    #[error("post-process control failed closed")]
    RuntimeContract,
}

/// A typed failure from a direct post-process invocation.
#[derive(Debug, Error)]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "the failure owns terminal evidence inline without allocating on the rejection path"
)]
pub enum PostProcessRunError {
    /// The invocation could not complete and retains its original owned failure state.
    #[error("post-process invocation failed: {failure}")]
    Invocation {
        #[source]
        failure: crate::PostProcessInvocationFailure,
    },
    /// The bounded resource policy could not be prepared before operation startup.
    #[error("post-process resource policy could not be initialized")]
    ResourcePolicyInitialization,

    /// Triangulation failed without replacing the input Scene.
    #[error("triangulation failed: {failure}")]
    Triangulation {
        #[source]
        failure: crate::TriangulationFailure,
    },
    /// Normal generation failed without replacing the input Scene.
    #[error("normal generation failed: {failure}")]
    Normals {
        #[source]
        failure: crate::NormalFailure,
    },
    /// Tangent generation failed without replacing the input Scene.
    #[error("tangent generation failed: {failure}")]
    Tangents {
        #[source]
        failure: crate::TangentFailure,
    },
    #[error("triangle preparation failed: {failure}")]
    Preparation {
        #[source]
        failure: crate::PreparationFailure,
    },
    /// Spatial conversion failed without replacing the input Scene.
    #[error("scene space conversion failed: {failure}")]
    SpaceConversion {
        #[source]
        failure: crate::SpaceConversionFailure,
    },
}

pub(crate) fn project_control_cause(cause: ControlCause) -> PostProcessControlCause {
    match cause {
        ControlCause::Cancelled { origin } => PostProcessControlCause::Cancelled {
            origin: match origin {
                CancellationOrigin::Signal => PostProcessCancellationOrigin::Signal,
                CancellationOrigin::Observer => PostProcessCancellationOrigin::Observer,
            },
        },
        ControlCause::DeadlineExceeded => PostProcessControlCause::DeadlineExceeded,
        ControlCause::ObserverPanicked | ControlCause::CancellationSignalPanicked => {
            PostProcessControlCause::ExtensionFailed
        }
        ControlCause::InvalidProgress { .. } => PostProcessControlCause::ProgressContract,
        ControlCause::ProgressStorage { .. } => PostProcessControlCause::EvidenceUnavailable,
        _ => PostProcessControlCause::RuntimeContract,
    }
}
