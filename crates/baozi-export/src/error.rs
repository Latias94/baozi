use baozi_core::ValidationError;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExportErrorKind {
    #[error("invalid scene: {0}")]
    Validation(#[from] ValidationError),
    #[error("{message} [{code}]")]
    UnsupportedFeature { code: &'static str, message: String },
    #[error("invalid export data: {0}")]
    InvalidData(String),
    #[error("no registered exporter matches {0:?}")]
    UnknownFormat(String),
    #[error("format ID or extension for {0} is already registered")]
    DuplicateFormat(&'static str),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("could not write {name:?}: {source}")]
    Asset {
        name: String,
        #[source]
        source: std::io::Error,
    },
}

/// An owned export error with a small, stable stack footprint.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct ExportError(Box<ExportErrorKind>);

const _: () = assert!(std::mem::size_of::<ExportError>() <= 24);

impl ExportError {
    pub fn kind(&self) -> &ExportErrorKind {
        &self.0
    }
}

impl From<ExportErrorKind> for ExportError {
    fn from(value: ExportErrorKind) -> Self {
        Self(Box::new(value))
    }
}

impl From<std::io::Error> for ExportError {
    fn from(value: std::io::Error) -> Self {
        ExportErrorKind::Io(value).into()
    }
}
