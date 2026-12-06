/// Reason why post-processing could not finish.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PostProcessErrorKind {
    /// An operation observed a cancellation request or reached its deadline.
    #[error("post-processing cancelled")]
    Cancelled,
    /// Invalid pass configuration or source data.
    #[error("{0}")]
    Invalid(String),
    /// An operation would exceed a configured resource limit.
    #[error("{0}")]
    LimitExceeded(String),
    /// A scene failed structural validation.
    #[error("post-processing produced an invalid scene: {0}")]
    Validation(#[from] baozi_core::ValidationError),
    /// A memory reservation failed.
    #[error("could not reserve post-processing memory: {0}")]
    Allocation(#[from] std::collections::TryReserveError),
}

/// An error returned by a post-process pass or pipeline.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct PostProcessError(Box<PostProcessErrorKind>);

const _: () = assert!(std::mem::size_of::<PostProcessError>() <= 24);

impl PostProcessError {
    /// Creates an error describing invalid configuration or data.
    pub fn invalid(message: impl Into<String>) -> Self {
        PostProcessErrorKind::Invalid(message.into()).into()
    }

    /// Borrows the reason for the failure.
    pub fn kind(&self) -> &PostProcessErrorKind {
        &self.0
    }

    /// Returns a stable machine-readable code for the error kind.
    pub fn code(&self) -> &'static str {
        match self.kind() {
            PostProcessErrorKind::Cancelled => "postprocess.cancelled",
            PostProcessErrorKind::Invalid(_) => "postprocess.invalid_data",
            PostProcessErrorKind::LimitExceeded(_) => "postprocess.limit_exceeded",
            PostProcessErrorKind::Validation(_) => "postprocess.validation",
            PostProcessErrorKind::Allocation(_) => "postprocess.allocation",
        }
    }
}

impl From<PostProcessErrorKind> for PostProcessError {
    fn from(error: PostProcessErrorKind) -> Self {
        Self(Box::new(error))
    }
}

impl From<baozi_core::ValidationError> for PostProcessError {
    fn from(error: baozi_core::ValidationError) -> Self {
        match error {
            baozi_core::ValidationError::Cancelled => PostProcessErrorKind::Cancelled,
            error => PostProcessErrorKind::Validation(error),
        }
        .into()
    }
}

impl From<std::collections::TryReserveError> for PostProcessError {
    fn from(error: std::collections::TryReserveError) -> Self {
        PostProcessErrorKind::Allocation(error).into()
    }
}
