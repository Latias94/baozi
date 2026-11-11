use baozi_operation::{
    CancellationToken, ControlCause, LedgerLimitsError, OperationControl, OperationOwner,
    ProgressPhase, ProgressUnit, StoreDimensionKey, StoreKeyDomain, StoreKeyDomainCreateError,
    StorePrepareError, StoreRuntimeError,
};
use std::fmt;
use std::time::Instant;

mod resource;
pub(crate) mod runtime;

pub use resource::PostProcessResourceEvidence;

/// The original startup or physical finalization failure of a direct Scene edit.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PostProcessInvocationCause {
    #[error("Scene edit vocabulary could not be created: {0}")]
    Vocabulary(#[source] StoreKeyDomainCreateError),
    #[error("Scene edit resource policy could not be admitted: {0}")]
    Limits(#[source] LedgerLimitsError<StoreDimensionKey>),
    #[error("Scene edit startup failed: {0}")]
    Runtime(#[source] StoreRuntimeError),
    #[error("Scene edit finalization was contained: {0}")]
    Finalization(#[source] StorePrepareError),
}

/// Owns the original cause and vocabulary when no qualified terminal snapshot is available.
#[derive(Debug)]
pub struct PostProcessInvocationFailure {
    cause: PostProcessInvocationCause,
    domain: Option<StoreKeyDomain>,
    cleanup_control: Option<ControlCause>,
    preparation_resources: Option<PostProcessResourceEvidence>,
}

impl PostProcessInvocationFailure {
    pub(crate) fn vocabulary(cause: StoreKeyDomainCreateError) -> Self {
        Self {
            cause: PostProcessInvocationCause::Vocabulary(cause),
            domain: None,
            cleanup_control: None,
            preparation_resources: None,
        }
    }

    pub(crate) fn limits(
        cause: LedgerLimitsError<StoreDimensionKey>,
        domain: StoreKeyDomain,
    ) -> Self {
        Self {
            cause: PostProcessInvocationCause::Limits(cause),
            domain: Some(domain),
            cleanup_control: None,
            preparation_resources: None,
        }
    }

    pub(crate) fn runtime(cause: StoreRuntimeError, domain: StoreKeyDomain) -> Self {
        Self {
            cause: PostProcessInvocationCause::Runtime(cause),
            domain: Some(domain),
            cleanup_control: None,
            preparation_resources: None,
        }
    }

    pub(crate) fn finalization(cause: StorePrepareError, domain: StoreKeyDomain) -> Self {
        Self {
            cause: PostProcessInvocationCause::Finalization(cause),
            domain: Some(domain),
            cleanup_control: None,
            preparation_resources: None,
        }
    }

    pub(crate) fn finish_unstarted(mut self, control: RuntimePostProcessControl) -> Self {
        self.cleanup_control = control.finish_read_only(None).err();
        self
    }

    pub(crate) fn with_preparation_resources(
        mut self,
        resources: PostProcessResourceEvidence,
    ) -> Self {
        self.preparation_resources = Some(resources);
        self
    }

    /// Borrows read-only discovery counters from before direct invocation startup.
    pub const fn preparation_resources(&self) -> Option<&PostProcessResourceEvidence> {
        self.preparation_resources.as_ref()
    }

    /// Borrows the original startup or finalization cause, with its detailed source chain.
    pub const fn cause(&self) -> &PostProcessInvocationCause {
        &self.cause
    }

    /// Borrows the original vocabulary, if its creation completed before failure.
    pub const fn domain(&self) -> Option<&StoreKeyDomain> {
        self.domain.as_ref()
    }

    /// Borrows detailed control rejection when startup observed it.
    pub const fn control_cause(&self) -> Option<&ControlCause> {
        match &self.cause {
            PostProcessInvocationCause::Runtime(StoreRuntimeError::Control(cause)) => Some(cause),
            _ => self.cleanup_control.as_ref(),
        }
    }
}

impl fmt::Display for PostProcessInvocationFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.cause, formatter)
    }
}

impl std::error::Error for PostProcessInvocationFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

/// Owner marker for direct post-process operation capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PostProcessOwner;

impl OperationOwner for PostProcessOwner {}

/// Progress phases for direct post-process operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum PostProcessProgressPhase {
    Publication,
}

impl ProgressPhase for PostProcessProgressPhase {
    fn order(self) -> u32 {
        self as u32
    }

    fn stable_id(self) -> &'static str {
        match self {
            Self::Publication => "postprocess-publication",
        }
    }
}

/// Stable post-process progress units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum PostProcessProgressUnit {
    Scene,
}

impl ProgressUnit for PostProcessProgressUnit {
    fn stable_id(self) -> &'static str {
        match self {
            Self::Scene => "scene",
        }
    }
}

pub(crate) type RuntimePostProcessControl =
    OperationControl<PostProcessProgressPhase, PostProcessProgressUnit>;

/// A cloneable cancellation token owned by the post-process API.
#[derive(Debug, Clone, Default)]
pub struct PostProcessCancellationToken {
    inner: CancellationToken,
}

impl PostProcessCancellationToken {
    /// Creates an active token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation. This transition cannot be reversed.
    pub fn cancel(&self) {
        self.inner.cancel();
    }

    /// Returns whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
}

/// Invocation-local cancellation and deadline control.
#[derive(Default)]
pub struct PostProcessControl {
    inner: RuntimePostProcessControl,
}

impl PostProcessControl {
    /// Installs a post-process-owned cancellation token.
    pub fn with_cancellation(mut self, cancellation: PostProcessCancellationToken) -> Self {
        self.inner = self.inner.with_cancellation(cancellation.inner);
        self
    }

    /// Installs a deadline backstop.
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.inner = self.inner.with_deadline(deadline);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_cancellation_signal(
        mut self,
        cancellation: impl baozi_operation::CancellationSignal,
    ) -> Self {
        self.inner = self.inner.with_cancellation(cancellation);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_progress_observer(
        mut self,
        observer: impl baozi_operation::ProgressObserver<
            PostProcessProgressPhase,
            PostProcessProgressUnit,
        >,
    ) -> Self {
        self.inner = self.inner.with_progress_observer(observer);
        self
    }

    pub(crate) fn into_runtime(self) -> RuntimePostProcessControl {
        self.inner
    }
}

impl fmt::Debug for PostProcessControl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PostProcessControl")
            .finish_non_exhaustive()
    }
}
