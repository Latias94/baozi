use std::sync::Arc;

use crate::{AssetPath, PathError, SourceLocation};
use baozi_core::ValidationError;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IoError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("external asset references are disabled")]
    ExternalDenied,
    #[error("asset is outside the filesystem root")]
    OutsideRoot,
    #[error("path is unsupported by this asset backend")]
    UnsupportedPath,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImportErrorKind {
    #[error("{message}")]
    InvalidData {
        message: String,
        location: Option<SourceLocation>,
    },
    #[error("could not open or read {path}: {source}")]
    Asset {
        path: AssetPath,
        #[source]
        source: IoError,
    },
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("import cancelled")]
    Cancelled,
    #[error("{resource} limit exceeded ({actual} > {maximum})")]
    LimitExceeded {
        resource: &'static str,
        maximum: u64,
        actual: u64,
    },
    #[error("could not reserve {additional} additional elements for {resource}")]
    Allocation {
        resource: &'static str,
        additional: usize,
    },
    #[error("no registered format recognized {0}")]
    UnknownFormat(AssetPath),
    #[error("more than one format matched: {0:?}")]
    AmbiguousFormat(Vec<&'static str>),
    #[error("format ID {0} is already registered")]
    DuplicateFormat(&'static str),
    #[error("the primary stream has already been taken")]
    StreamTaken,
    #[error("invalid imported scene: {0}")]
    Validation(#[from] ValidationError),
    #[error("{0}")]
    Processing(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// An owned import failure. Clones share the original details and source error.
#[derive(Debug, Clone, thiserror::Error)]
#[error(transparent)]
pub struct ImportError(Arc<ImportErrorKind>);

const _: () = assert!(std::mem::size_of::<ImportError>() <= 24);

impl ImportError {
    pub fn kind(&self) -> &ImportErrorKind {
        &self.0
    }

    pub fn invalid_data(message: impl Into<String>) -> Self {
        ImportErrorKind::InvalidData {
            message: message.into(),
            location: None,
        }
        .into()
    }

    pub fn invalid_at(message: impl Into<String>, location: SourceLocation) -> Self {
        ImportErrorKind::InvalidData {
            message: message.into(),
            location: Some(location),
        }
        .into()
    }

    pub(crate) fn asset(path: &AssetPath, source: impl Into<IoError>) -> Self {
        ImportErrorKind::Asset {
            path: path.clone(),
            source: source.into(),
        }
        .into()
    }
}

impl From<ImportErrorKind> for ImportError {
    fn from(error: ImportErrorKind) -> Self {
        Self(Arc::new(error))
    }
}

impl From<PathError> for ImportError {
    fn from(error: PathError) -> Self {
        ImportErrorKind::Path(error).into()
    }
}

impl From<ValidationError> for ImportError {
    fn from(error: ValidationError) -> Self {
        ImportErrorKind::Validation(error).into()
    }
}
