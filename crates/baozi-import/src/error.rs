use std::{error::Error, fmt, sync::Arc};

use crate::{
    AssetPath, Diagnostic, FormatInfo, ObservedAsset, PathError, SourceLocation,
    diagnostic::LocationSuffix,
};
use baozi_core::ValidationError;

/// A failure returned by an asset I/O backend.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IoError {
    /// An underlying stream or filesystem error.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// A lexical asset path error.
    #[error("{0}")]
    Path(#[from] PathError),
    /// The import has no backend for opening external assets.
    #[error("no asset I/O backend is configured")]
    NoBackend,
    /// A backend policy explicitly denies external references.
    #[error("external asset references are disabled")]
    ExternalDenied,
    /// The resolved asset is outside the backend's root.
    #[error("asset is outside the filesystem root")]
    OutsideRoot,
    /// The backend cannot handle this type of path.
    #[error("path is unsupported by this asset backend")]
    UnsupportedPath,
    /// The backend does not implement this operation.
    #[error("operation is unsupported by this asset backend")]
    Unsupported,
    /// The operation observed a cancellation request.
    #[error("import cancelled")]
    Cancelled,
    /// The backend's resource limit was exceeded.
    #[error("{resource} limit exceeded ({actual} > {maximum})")]
    LimitExceeded {
        /// Name of the resource being limited.
        resource: &'static str,
        /// Configured limit for the resource.
        maximum: u64,
        /// Requested resource count or size.
        actual: u64,
    },
}

impl IoError {
    /// Returns a stable machine-readable category for this I/O failure.
    pub fn code(&self) -> &'static str {
        use std::io::ErrorKind;

        match self {
            Self::Io(error) => match error.kind() {
                ErrorKind::NotFound => "io.not_found",
                ErrorKind::PermissionDenied => "io.permission_denied",
                ErrorKind::UnexpectedEof => "io.unexpected_eof",
                ErrorKind::InvalidData => "io.invalid_data",
                ErrorKind::InvalidInput => "io.invalid_input",
                _ => "io.failure",
            },
            Self::Path(_) => "io.path",
            Self::NoBackend => "io.no_backend",
            Self::ExternalDenied => "io.external_denied",
            Self::OutsideRoot => "io.outside_root",
            Self::UnsupportedPath => "io.unsupported_path",
            Self::Unsupported => "io.unsupported",
            Self::Cancelled => "import.cancelled",
            Self::LimitExceeded { .. } => "import.limit_exceeded",
        }
    }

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

/// The cause and details of a failed import operation.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImportErrorKind {
    /// The asset contains malformed data or violates a format requirement.
    #[error("{message}{}", LocationSuffix(.location.as_ref()))]
    InvalidData {
        /// Human-readable explanation of the failure.
        message: String,
        /// Location of the offending data, when known.
        location: Option<SourceLocation>,
    },
    /// An asset could not be opened or read.
    #[error("could not open or read {path}: {source}")]
    Asset {
        /// Path of the asset being opened or read.
        path: AssetPath,
        /// Underlying I/O error.
        #[source]
        source: IoError,
    },
    /// A declared reference could not be resolved.
    #[error("could not resolve {reference:?} from {origin}: {source}")]
    Reference {
        /// Asset containing the reference.
        origin: AssetPath,
        /// Reference as passed to the resolver.
        reference: String,
        /// Underlying resolver error.
        #[source]
        source: IoError,
    },
    /// A supplied asset path was invalid.
    #[error("{0}")]
    Path(#[from] PathError),
    /// The operation observed a cancellation request.
    #[error("import cancelled")]
    Cancelled,
    /// The import or a backend exceeded a configured resource limit.
    #[error("{resource} limit exceeded ({actual} > {maximum})")]
    LimitExceeded {
        /// Name of the resource being limited.
        resource: &'static str,
        /// Limit for the resource.
        maximum: u64,
        /// Requested resource count or size.
        actual: u64,
    },
    /// A fallible capacity reservation could not be fulfilled.
    #[error("could not reserve {additional} additional elements for {resource}")]
    Allocation {
        /// Name of the collection or allocation.
        resource: &'static str,
        /// Additional elements requested by the caller.
        additional: usize,
    },
    /// No registered format recognized the asset.
    #[error("no registered format recognized {0}")]
    UnknownFormat(AssetPath),
    /// The explicitly requested format ID is not registered.
    #[error("no importer registered for format ID {0:?}")]
    UnknownFormatId(String),
    /// Multiple registered formats matched with the highest confidence.
    #[error("more than one format matched: {0:?}")]
    AmbiguousFormat(Vec<&'static str>),
    /// The registry already contains the given format ID.
    #[error("format ID {0} is already registered")]
    DuplicateFormat(&'static str),
    /// A plugin already took ownership of the primary stream.
    #[error("the primary stream has already been taken")]
    StreamTaken,
    /// The assembled scene failed structural validation.
    #[error("invalid imported scene: {0}")]
    Validation(#[from] ValidationError),
    /// A component reported a processing failure.
    #[error("{0}")]
    Processing(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// An owned import failure. Clones share the original details and source error.
#[derive(Debug, Clone)]
pub struct ImportError {
    kind: Arc<ImportErrorKind>,
    context: Option<Arc<FailureContext>>,
}

const _: () = assert!(std::mem::size_of::<ImportError>() <= 24);

#[derive(Debug, Clone, Default)]
struct FailureContext {
    location: Option<SourceLocation>,
    asset_path: Option<AssetPath>,
    preserved_nested_observation: Option<AssetPath>,
    primary: Option<AssetPath>,
    format: Option<FormatInfo>,
    observed_assets: Vec<ObservedAsset>,
    diagnostics: Vec<Diagnostic>,
}

impl ImportError {
    /// Borrows the error kind and its details.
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
            _ => self
                .context
                .as_ref()
                .and_then(|context| context.location.as_ref()),
        }
    }

    /// Attaches a location to a failure that does not already have one.
    pub fn with_location(mut self, location: SourceLocation) -> Self {
        if self.location().is_none() {
            self.context_mut().location = Some(location);
        }
        self
    }

    /// Returns a stable machine-readable code for the error kind or underlying I/O failure.
    pub fn code(&self) -> &'static str {
        match self.kind() {
            ImportErrorKind::Asset { source, .. } | ImportErrorKind::Reference { source, .. } => {
                source.code()
            }
            ImportErrorKind::InvalidData { .. } => "import.invalid_data",
            ImportErrorKind::Path(_) => "import.path",
            ImportErrorKind::Cancelled => "import.cancelled",
            ImportErrorKind::LimitExceeded { .. } => "import.limit_exceeded",
            ImportErrorKind::Allocation { .. } => "import.allocation",
            ImportErrorKind::UnknownFormat(_) => "import.unknown_format",
            ImportErrorKind::UnknownFormatId(_) => "import.unknown_format_id",
            ImportErrorKind::AmbiguousFormat(_) => "import.ambiguous_format",
            ImportErrorKind::DuplicateFormat(_) => "import.duplicate_format",
            ImportErrorKind::StreamTaken => "import.stream_taken",
            ImportErrorKind::Validation(_) => "import.validation",
            ImportErrorKind::Processing(_) => "import.processing",
        }
    }

    /// Returns the selected format, when selection succeeded before the failure.
    pub fn format(&self) -> Option<FormatInfo> {
        self.context.as_ref().and_then(|context| context.format)
    }

    /// Returns the offending asset, or the primary asset if there is no more specific location.
    pub fn asset_path(&self) -> Option<&AssetPath> {
        self.context
            .as_ref()
            .and_then(|context| context.asset_path.as_ref())
            .or(match self.kind() {
                ImportErrorKind::Asset { path, .. } | ImportErrorKind::UnknownFormat(path) => {
                    Some(path)
                }
                _ => None,
            })
            .or_else(|| self.location().and_then(|location| location.path.as_ref()))
            .or(match self.kind() {
                ImportErrorKind::Reference { origin, .. } => Some(origin),
                _ => None,
            })
            .or_else(|| {
                self.context
                    .as_ref()
                    .and_then(|context| context.primary.as_ref())
            })
    }

    /// Returns asset observations made before the enclosing operation failed, in first-seen order.
    pub fn observed_assets(&self) -> &[ObservedAsset] {
        self.context
            .as_ref()
            .map_or(&[], |context| context.observed_assets.as_slice())
    }

    /// Returns diagnostics retained before the enclosing operation failed.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        self.context
            .as_ref()
            .map_or(&[], |context| context.diagnostics.as_slice())
    }

    /// Moves out the retained diagnostics without changing the rest of this error.
    pub fn take_diagnostics(&mut self) -> Vec<Diagnostic> {
        self.context.as_mut().map_or_else(Vec::new, |context| {
            std::mem::take(&mut Arc::make_mut(context).diagnostics)
        })
    }

    /// Identifies the asset whose data or access caused this error.
    pub fn with_asset_path(mut self, path: AssetPath) -> Self {
        self.context_mut().asset_path = Some(path);
        self
    }

    pub(crate) fn with_preserved_nested_observation(mut self, path: &AssetPath) -> Self {
        self.context_mut().preserved_nested_observation = Some(path.clone());
        self
    }

    pub(crate) fn preserves_nested_observation(&self, path: &AssetPath) -> bool {
        self.context
            .as_ref()
            .and_then(|context| context.preserved_nested_observation.as_ref())
            == Some(path)
    }

    /// Attaches the enclosing import's report to a failure without replacing its cause.
    ///
    /// Host adapters can use this when an operation fails after parsing but before serving
    /// the report to their caller.
    pub fn with_import_context(
        mut self,
        format: Option<FormatInfo>,
        primary: Option<AssetPath>,
        observed_assets: Vec<ObservedAsset>,
        diagnostics: Vec<Diagnostic>,
    ) -> Self {
        let context = self.context_mut();
        context.format = format.or(context.format);
        context.primary = primary.or_else(|| context.primary.take());
        context.observed_assets = observed_assets;
        context.diagnostics = diagnostics;
        self
    }

    fn context_mut(&mut self) -> &mut FailureContext {
        Arc::make_mut(self.context.get_or_insert_with(Arc::default))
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

    /// Returns whether the underlying I/O error reports a missing asset.
    pub fn is_not_found(&self) -> bool {
        matches!(self.io_error(), Some(IoError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound)
    }

    /// Creates a malformed-data error without a known source location.
    pub fn invalid_data(message: impl Into<String>) -> Self {
        ImportErrorKind::InvalidData {
            message: message.into(),
            location: None,
        }
        .into()
    }

    /// Creates a malformed-data error at the given source location.
    pub fn invalid_at(message: impl Into<String>, location: SourceLocation) -> Self {
        ImportErrorKind::InvalidData {
            message: message.into(),
            location: Some(location),
        }
        .into()
    }

    /// Creates a limit error with the requested count followed by its maximum.
    pub fn limit_exceeded(resource: &'static str, actual: u64, maximum: u64) -> Self {
        ImportErrorKind::LimitExceeded {
            resource,
            actual,
            maximum,
        }
        .into()
    }

    /// Creates an allocation error for a failed reservation of additional elements.
    pub fn allocation(resource: &'static str, additional: usize) -> Self {
        ImportErrorKind::Allocation {
            resource,
            additional,
        }
        .into()
    }

    /// Adds the asset path to an I/O failure, preserving limit and cancellation kinds.
    pub fn asset(path: &AssetPath, source: impl Into<IoError>) -> Self {
        let result = Self::from_io(source.into(), |source| ImportErrorKind::Asset {
            path: path.clone(),
            source,
        });
        if matches!(result.kind(), ImportErrorKind::Asset { .. }) {
            result
        } else {
            result.with_asset_path(path.clone())
        }
    }

    pub(crate) fn reference(origin: &AssetPath, reference: &str, source: IoError) -> Self {
        Self::from_io(source, |source| ImportErrorKind::Reference {
            origin: origin.clone(),
            reference: reference.to_owned(),
            source,
        })
    }

    pub(crate) fn from_io(source: IoError, wrap: impl FnOnce(IoError) -> ImportErrorKind) -> Self {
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
            &LocationSuffix(
                self.context
                    .as_ref()
                    .and_then(|context| context.location.as_ref()),
            ),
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
            context: None,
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
        match error {
            ValidationError::Cancelled => ImportErrorKind::Cancelled,
            error => ImportErrorKind::Validation(error),
        }
        .into()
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
        let location = SourceLocation::new(AssetPath::new("models/mesh.obj").unwrap())
            .with_line(Some(7))
            .with_column(Some(4))
            .with_byte_span(Some(26..33));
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
