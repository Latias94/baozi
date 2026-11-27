use std::{error::Error, fmt, sync::Arc};

use crate::{AssetPath, PathError, SourceLocation, diagnostic::LocationSuffix};
use baozi_core::ValidationError;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IoError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Path(#[from] PathError),
    #[error("no asset I/O backend is configured")]
    NoBackend,
    #[error("external asset references are disabled")]
    ExternalDenied,
    #[error("asset is outside the filesystem root")]
    OutsideRoot,
    #[error("path is unsupported by this asset backend")]
    UnsupportedPath,
    #[error("import cancelled")]
    Cancelled,
    #[error("{resource} limit exceeded ({actual} > {maximum})")]
    LimitExceeded {
        resource: &'static str,
        maximum: u64,
        actual: u64,
    },
}

impl IoError {
    pub(crate) fn check_limit(
        resource: &'static str,
        actual: u64,
        maximum: u64,
    ) -> Result<(), Self> {
        if actual <= maximum {
            Ok(())
        } else {
            Err(Self::LimitExceeded {
                resource,
                maximum,
                actual,
            })
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImportErrorKind {
    #[error("{message}{}", LocationSuffix(.location.as_ref()))]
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
    #[error("could not resolve {reference:?} from {origin}: {source}")]
    Reference {
        origin: AssetPath,
        reference: String,
        #[source]
        source: IoError,
    },
    #[error("{0}")]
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
#[derive(Debug, Clone)]
pub struct ImportError {
    kind: Arc<ImportErrorKind>,
    attached_location: Option<Arc<SourceLocation>>,
}

const _: () = assert!(std::mem::size_of::<ImportError>() <= 24);

impl ImportError {
    pub fn kind(&self) -> &ImportErrorKind {
        &self.kind
    }

    /// Returns the location of the failure, when known.
    pub fn location(&self) -> Option<&SourceLocation> {
        match self.kind() {
            ImportErrorKind::InvalidData {
                location: Some(location),
                ..
            } => Some(location),
            _ => self.attached_location.as_deref(),
        }
    }

    /// Attaches a location to a failure that does not already have one.
    pub fn with_location(mut self, location: SourceLocation) -> Self {
        if self.location().is_none() {
            self.attached_location = Some(Arc::new(location));
        }
        self
    }

    /// Returns the I/O error from opening, reading, or resolving an asset.
    pub fn io_error(&self) -> Option<&IoError> {
        match self.kind() {
            ImportErrorKind::Asset { source, .. } | ImportErrorKind::Reference { source, .. } => {
                Some(source)
            }
            _ => None,
        }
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

    /// Adds the asset path to an I/O failure, preserving limit and cancellation kinds.
    pub fn asset(path: &AssetPath, source: impl Into<IoError>) -> Self {
        Self::from_io(source.into(), |source| ImportErrorKind::Asset {
            path: path.clone(),
            source,
        })
    }

    pub(crate) fn reference(origin: &AssetPath, reference: &str, source: IoError) -> Self {
        Self::from_io(source, |source| ImportErrorKind::Reference {
            origin: origin.clone(),
            reference: reference.to_owned(),
            source,
        })
    }

    fn from_io(source: IoError, wrap: impl FnOnce(IoError) -> ImportErrorKind) -> Self {
        match source {
            IoError::Cancelled => ImportErrorKind::Cancelled,
            IoError::LimitExceeded {
                resource,
                maximum,
                actual,
            } => ImportErrorKind::LimitExceeded {
                resource,
                maximum,
                actual,
            },
            source => wrap(source),
        }
        .into()
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.kind(), formatter)?;
        fmt::Display::fmt(
            &LocationSuffix(self.attached_location.as_deref()),
            formatter,
        )
    }
}

impl Error for ImportError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.kind().source()
    }
}

impl From<ImportErrorKind> for ImportError {
    fn from(error: ImportErrorKind) -> Self {
        Self {
            kind: Arc::new(error),
            attached_location: None,
        }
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

#[cfg(test)]
mod tests {
    use std::{error::Error, io};

    use super::*;

    #[test]
    fn asset_error_keeps_the_original_io_error_in_its_source_chain() {
        let path = AssetPath::new("models/mesh.obj").unwrap();
        let error = ImportError::asset(&path, io::Error::from(io::ErrorKind::NotFound));
        let source = error
            .source()
            .and_then(|source| source.downcast_ref::<IoError>())
            .expect("the import source should be an IoError");
        assert!(std::ptr::eq(error.io_error().unwrap(), source));
        let cause = source
            .source()
            .and_then(|source| source.downcast_ref::<io::Error>())
            .expect("the I/O source should be the original std::io::Error");
        assert_eq!(cause.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn io_path_error_keeps_its_path_source() {
        let error = IoError::from(PathError::Escape);
        assert_eq!(
            error.source().and_then(|source| source.downcast_ref()),
            Some(&PathError::Escape)
        );
    }

    #[test]
    fn import_path_error_keeps_its_path_source() {
        let error = ImportError::from(PathError::Empty);
        assert_eq!(
            error.source().and_then(|source| source.downcast_ref()),
            Some(&PathError::Empty)
        );
        assert_eq!(
            error
                .kind()
                .source()
                .and_then(|source| source.downcast_ref()),
            Some(&PathError::Empty)
        );
        assert!(error.io_error().is_none());
    }

    #[test]
    fn reference_error_keeps_the_origin_reference_and_path_source() {
        let origin = AssetPath::new("mesh.obj").unwrap();
        let reference = "../textures/albedo.png";
        let error = ImportError::reference(&origin, reference, PathError::Escape.into());

        let ImportErrorKind::Reference {
            origin: error_origin,
            reference: error_reference,
            ..
        } = error.kind()
        else {
            panic!("expected a reference error");
        };
        assert_eq!(error_origin, &origin);
        assert_eq!(error_reference, reference);
        assert_eq!(
            error.to_string(),
            "could not resolve \"../textures/albedo.png\" from mesh.obj: asset path traverses above its root"
        );
        let source = error.source().unwrap().downcast_ref::<IoError>().unwrap();
        assert!(std::ptr::eq(error.io_error().unwrap(), source));
        assert_eq!(
            source.source().and_then(|cause| cause.downcast_ref()),
            Some(&PathError::Escape)
        );
    }

    #[test]
    fn missing_backend_is_distinct_from_explicit_denial() {
        let origin = AssetPath::new("mesh.obj").unwrap();
        let no_backend = ImportError::reference(&origin, "mesh.mtl", IoError::NoBackend);
        let denied = ImportError::reference(&origin, "mesh.mtl", IoError::ExternalDenied);
        assert!(matches!(no_backend.io_error(), Some(IoError::NoBackend)));
        assert!(matches!(denied.io_error(), Some(IoError::ExternalDenied)));
        assert_ne!(no_backend.to_string(), denied.to_string());
    }

    #[test]
    fn invalid_data_display_includes_the_source_location() {
        let location = SourceLocation {
            path: Some(AssetPath::new("models/mesh.obj").unwrap()),
            line: Some(7),
            column: Some(4),
            byte_span: Some(26..33),
        };
        let error = ImportError::invalid_at("invalid vertex", location.clone())
            .with_location(SourceLocation::default());
        assert_eq!(error.location(), Some(&location));
        assert_eq!(
            error.to_string(),
            "invalid vertex at models/mesh.obj:7:4 (bytes 26..33)"
        );
    }

    #[test]
    fn invalid_data_display_without_a_location_keeps_the_original_message() {
        let error = ImportError::invalid_data("invalid vertex");
        assert!(error.location().is_none());
        assert_eq!(error.to_string(), "invalid vertex");
    }
}
