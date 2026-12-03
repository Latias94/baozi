use baozi_core::ValidationError;

/// The reason an export failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExportErrorKind {
    /// The scene did not pass structural validation.
    #[error("invalid scene: {0}")]
    Validation(#[from] ValidationError),
    /// The encoder or target cannot represent the requested output.
    #[error("{message} [{code}]")]
    UnsupportedFeature {
        /// Stable identifier for this kind of limitation.
        code: &'static str,
        /// Description of the limitation for this export.
        message: String,
    },
    /// The encoder or target received invalid data.
    #[error("invalid export data: {0}")]
    InvalidData(String),
    /// No encoder matches the requested format ID or filename.
    #[error("no registered exporter matches {0:?}")]
    UnknownFormat(String),
    /// The given ID or one of its extensions is already registered.
    #[error("format ID or extension for {0} is already registered")]
    DuplicateFormat(&'static str),
    /// Export was cancelled during validation or encoding, or before publication began.
    #[error("export cancelled")]
    Cancelled,
    /// An encoder or a direct writer reported an I/O error.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// An I/O error writing a named resource.
    #[error("could not write {name:?}: {source}")]
    Asset {
        /// Filename of the resource being written.
        name: String,
        /// Error reported by the destination.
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
    /// Creates an error describing invalid input to an encoder or output target.
    pub fn invalid_data(message: impl Into<String>) -> Self {
        ExportErrorKind::InvalidData(message.into()).into()
    }

    /// Creates an error for a format or output limitation with a stable diagnostic code.
    pub fn unsupported(code: &'static str, message: impl Into<String>) -> Self {
        ExportErrorKind::UnsupportedFeature {
            code,
            message: message.into(),
        }
        .into()
    }

    /// Returns the structured reason for this failure.
    pub fn kind(&self) -> &ExportErrorKind {
        &self.0
    }

    /// Returns a stable machine-readable code for the error kind or format limitation.
    pub fn code(&self) -> &'static str {
        match self.kind() {
            ExportErrorKind::Validation(_) => "export.validation",
            ExportErrorKind::UnsupportedFeature { code, .. } => code,
            ExportErrorKind::InvalidData(_) => "export.invalid_data",
            ExportErrorKind::UnknownFormat(_) => "export.unknown_format",
            ExportErrorKind::DuplicateFormat(_) => "export.duplicate_format",
            ExportErrorKind::Cancelled => "export.cancelled",
            ExportErrorKind::Io(_) => "export.io",
            ExportErrorKind::Asset { .. } => "export.asset",
        }
    }

    pub(crate) fn map_io(self, map: impl FnOnce(std::io::Error) -> Self) -> Self {
        match *self.0 {
            ExportErrorKind::Io(source) => map(source),
            _ => self,
        }
    }
}

impl From<ExportErrorKind> for ExportError {
    fn from(value: ExportErrorKind) -> Self {
        Self(Box::new(value))
    }
}

impl From<ValidationError> for ExportError {
    fn from(value: ValidationError) -> Self {
        match value {
            ValidationError::Cancelled => ExportErrorKind::Cancelled,
            value => ExportErrorKind::Validation(value),
        }
        .into()
    }
}

impl From<std::io::Error> for ExportError {
    fn from(value: std::io::Error) -> Self {
        ExportErrorKind::Io(value).into()
    }
}
