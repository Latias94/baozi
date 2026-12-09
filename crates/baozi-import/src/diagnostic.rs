use std::{fmt, ops::Range};

use crate::AssetPath;

/// Severity of a diagnostic recorded during an import, in increasing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Severity {
    /// Additional information about the import.
    Info,
    /// A recoverable issue that may affect the result.
    Warning,
    /// A serious issue reported by the format plugin.
    Error,
}

/// A source path with optional text coordinates and a byte range.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SourceLocation {
    /// Asset containing the data, when known.
    pub path: Option<AssetPath>,
    /// Half-open byte range in the asset, when available.
    pub byte_span: Option<Range<usize>>,
    /// One-based source line, when available.
    pub line: Option<usize>,
    /// One-based source column, when available.
    pub column: Option<usize>,
}

impl SourceLocation {
    /// Identifies an asset before any coordinates are known.
    pub fn new(path: AssetPath) -> Self {
        Self {
            path: Some(path),
            ..Self::default()
        }
    }

    /// Sets the path of the asset containing the location.
    pub fn with_path(mut self, path: impl Into<Option<AssetPath>>) -> Self {
        self.path = path.into();
        self
    }

    /// Sets the one-based line number, when known.
    pub fn with_line(mut self, line: impl Into<Option<usize>>) -> Self {
        self.line = line.into();
        self
    }

    /// Sets the one-based column number, when known.
    pub fn with_column(mut self, column: impl Into<Option<usize>>) -> Self {
        self.column = column.into();
        self
    }

    /// Sets a half-open byte range in the asset, when known.
    pub fn with_byte_span(mut self, span: impl Into<Option<Range<usize>>>) -> Self {
        self.byte_span = span.into();
        self
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.path, self.line, self.column) {
            (Some(path), Some(line), Some(column)) => write!(formatter, "{path}:{line}:{column}")?,
            (Some(path), Some(line), None) => write!(formatter, "{path}:{line}")?,
            (Some(path), None, Some(column)) => write!(formatter, "{path}: column {column}")?,
            (Some(path), None, None) => write!(formatter, "{path}")?,
            (None, Some(line), Some(column)) => write!(formatter, "line {line}, column {column}")?,
            (None, Some(line), None) => write!(formatter, "line {line}")?,
            (None, None, Some(column)) => write!(formatter, "column {column}")?,
            (None, None, None) => {
                return match &self.byte_span {
                    Some(span) => write!(formatter, "bytes {span:?}"),
                    None => formatter.write_str("unknown location"),
                };
            }
        }
        if let Some(span) = &self.byte_span {
            write!(formatter, " (bytes {span:?})")?;
        }
        Ok(())
    }
}

pub(super) struct LocationSuffix<'location>(pub(super) Option<&'location SourceLocation>);

impl fmt::Display for LocationSuffix<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(location) = self.0 {
            write!(formatter, " at {location}")?;
        }
        Ok(())
    }
}

/// Source entity associated with an import diagnostic. Indices are zero-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticSubject {
    /// An animation clip or one of its channels.
    Animation {
        /// Source clip index.
        clip: usize,
        /// Source channel index, or `None` for a clip-wide diagnostic.
        channel: Option<usize>,
    },
    /// A node in the source document.
    Node {
        /// Source node index.
        node: usize,
    },
    /// A primitive in a source mesh.
    Primitive {
        /// Source mesh index.
        mesh: usize,
        /// Primitive index within the source mesh.
        primitive: usize,
    },
    /// An image in the source document.
    Image {
        /// Source image index.
        image_index: usize,
    },
}

/// A structured message reported by a format plugin during import.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Diagnostic {
    /// Severity of the message.
    pub severity: Severity,
    /// Stable machine-readable identifier chosen by the plugin.
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
    /// Source location relevant to the message, when known.
    pub location: Option<SourceLocation>,
    /// Source entity relevant to the message, when known.
    pub subject: Option<DiagnosticSubject>,
}

impl Diagnostic {
    /// Creates an informational diagnostic.
    pub fn info(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Info, code, message)
    }

    /// Creates a warning about a recoverable issue.
    pub fn warning(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    /// Creates an error diagnostic for the import report.
    pub fn error(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    fn new(severity: Severity, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity,
            code,
            message: message.into(),
            location: None,
            subject: None,
        }
    }

    /// Attaches the source location to this diagnostic.
    pub fn at(mut self, location: SourceLocation) -> Self {
        self.location = Some(location);
        self
    }

    /// Attaches a source entity to this diagnostic.
    pub fn with_subject(mut self, subject: DiagnosticSubject) -> Self {
        self.subject = Some(subject);
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        write!(
            formatter,
            "{severity}[{}]: {}{}",
            self.code,
            self.message,
            LocationSuffix(self.location.as_ref())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_location_displays_byte_spans_with_or_without_a_path() {
        let mut location = SourceLocation::default().with_byte_span(Some(8..16));
        assert_eq!(location.to_string(), "bytes 8..16");

        location.path = Some(AssetPath::new("model.glb").unwrap());
        assert_eq!(location.to_string(), "model.glb (bytes 8..16)");
    }

    #[test]
    fn source_location_displays_coordinates_without_a_path() {
        let location = SourceLocation::default()
            .with_line(Some(9))
            .with_column(Some(2));
        assert_eq!(location.to_string(), "line 9, column 2");
        assert_eq!(SourceLocation::default().to_string(), "unknown location");
    }

    #[test]
    fn diagnostic_constructors_set_severity_and_display_code_and_message() {
        for (diagnostic, severity, expected) in [
            (
                Diagnostic::info("mesh.loaded", "mesh loaded"),
                Severity::Info,
                "info[mesh.loaded]: mesh loaded",
            ),
            (
                Diagnostic::warning("mesh.skipped", "mesh skipped"),
                Severity::Warning,
                "warning[mesh.skipped]: mesh skipped",
            ),
            (
                Diagnostic::error("mesh.invalid", "mesh is invalid"),
                Severity::Error,
                "error[mesh.invalid]: mesh is invalid",
            ),
        ] {
            assert_eq!(diagnostic.severity, severity);
            assert!(diagnostic.location.is_none());
            assert_eq!(diagnostic.to_string(), expected);
        }
    }

    #[test]
    fn diagnostic_display_includes_an_attached_location() {
        let location = SourceLocation::default()
            .with_path(Some(AssetPath::new("mesh.obj").unwrap()))
            .with_line(Some(5));
        let diagnostic = Diagnostic::warning("mesh.skipped", "mesh skipped").at(location);
        assert_eq!(
            diagnostic.to_string(),
            "warning[mesh.skipped]: mesh skipped at mesh.obj:5"
        );
    }
}
