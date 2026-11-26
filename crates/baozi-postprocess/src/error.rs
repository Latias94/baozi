#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PostProcessErrorKind {
    #[error("post-processing cancelled")]
    Cancelled,
    #[error("{0}")]
    Invalid(String),
    #[error("post-processing produced an invalid scene: {0}")]
    Validation(#[from] baozi_core::ValidationError),
    #[error("could not reserve post-processing memory: {0}")]
    Allocation(#[from] std::collections::TryReserveError),
}

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct PostProcessError(Box<PostProcessErrorKind>);

const _: () = assert!(std::mem::size_of::<PostProcessError>() <= 24);

impl PostProcessError {
    pub fn invalid(message: impl Into<String>) -> Self {
        PostProcessErrorKind::Invalid(message.into()).into()
    }

    pub fn kind(&self) -> &PostProcessErrorKind {
        &self.0
    }
}

impl From<PostProcessErrorKind> for PostProcessError {
    fn from(error: PostProcessErrorKind) -> Self {
        Self(Box::new(error))
    }
}

impl From<baozi_core::ValidationError> for PostProcessError {
    fn from(error: baozi_core::ValidationError) -> Self {
        PostProcessErrorKind::Validation(error).into()
    }
}

impl From<std::collections::TryReserveError> for PostProcessError {
    fn from(error: std::collections::TryReserveError) -> Self {
        PostProcessErrorKind::Allocation(error).into()
    }
}
