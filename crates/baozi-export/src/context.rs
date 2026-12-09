use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::fmt::{self, Write as _};

use baozi_core::SharedBytes;

use crate::options::check_cancelled;
use crate::util::{is_portable_sidecar, sanitize_component, sanitize_sidecar_stem, sanitize_stem};
use crate::{
    CancellationToken, ExportError, ExportFormatInfo, ExportMode, ExportOption, ExportOptions,
    ExportReport, ExportedAssets,
};

mod progress;

#[cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]
pub(crate) use progress::EncodeProgress;

/// An export message about representation loss or a format-specific transformation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ExportDiagnostic {
    /// Stable identifier for the diagnostic.
    pub code: &'static str,
    /// Description of the event for this export.
    pub message: String,
    /// Whether this is an informational message available in both export modes.
    pub informational: bool,
}

impl ExportDiagnostic {
    /// Creates a representation loss with a stable code and a message for this export.
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            informational: false,
        }
    }
}

impl fmt::Display for ExportDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = if self.informational {
            "info"
        } else {
            "warning"
        };
        write!(formatter, "{level}[{}]: {}", self.code, self.message)
    }
}

/// Policy and output details available to a format plugin during an export.
pub struct ExportContext<'a> {
    name: &'a str,
    sidecar_stem: String,
    options: &'a ExportOptions,
    diagnostics: Vec<ExportDiagnostic>,
    seen_diagnostics: HashSet<ExportDiagnostic>,
    projection_losses: Option<Vec<ExportDiagnostic>>,
    loss_occurred: bool,
    diagnostics_truncated: bool,
    pub(crate) sidecars: Option<Vec<(String, SidecarBytes)>>,
    sidecar_names: HashMap<String, SidecarName>,
}

impl fmt::Debug for ExportContext<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportContext")
            .field("name", &self.name)
            .field("mode", &self.options.mode())
            .field("diagnostic_count", &self.diagnostics.len())
            .field("sidecar_count", &self.sidecars.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

pub(crate) enum SidecarBytes {
    Owned(Vec<u8>),
    Shared(SharedBytes),
}

impl SidecarBytes {
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub(crate) fn as_slice(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Shared(bytes) => bytes,
        }
    }

    fn into_vec(self) -> Vec<u8> {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Shared(bytes) => bytes.into_vec(),
        }
    }
}

#[derive(PartialEq)]
enum SidecarName {
    Reserved,
    Staged,
}

impl<'a> ExportContext<'a> {
    pub(crate) fn new(name: &'a str, options: &'a ExportOptions, sidecars: bool) -> Self {
        Self {
            name,
            sidecar_stem: sanitize_sidecar_stem(name),
            options,
            diagnostics: Vec::new(),
            seen_diagnostics: HashSet::new(),
            projection_losses: None,
            loss_occurred: false,
            diagnostics_truncated: false,
            sidecars: sidecars.then(Vec::new),
            sidecar_names: HashMap::new(),
        }
    }

    /// Returns the requested name of the primary asset.
    pub fn name(&self) -> &str {
        self.name
    }

    /// Returns the loss policy for this export.
    pub fn mode(&self) -> ExportMode {
        self.options.mode()
    }

    /// Returns whether to diagnose narrowing positions to `f32`.
    pub fn f32_position_precision_check(&self) -> bool {
        self.options.f32_position_precision_check()
    }

    /// Returns the requested animation clip name, if supplied.
    pub fn animation_clip(&self) -> Option<&str> {
        self.options.animation_clip()
    }

    /// Returns the option configured for type `T`, if supplied.
    pub fn option<T: ExportOption>(&self) -> Option<&T> {
        self.options.option()
    }

    /// Borrows the cancellation token for passing to work performed by the plugin.
    pub fn cancellation(&self) -> &'a CancellationToken {
        self.options.cancellation()
    }

    /// Returns a cancellation error when the caller has requested cancellation.
    pub fn check_cancelled(&self) -> Result<(), ExportError> {
        check_cancelled(self.cancellation())
    }

    /// Sends progress and checks for cancellation before and after the callback.
    pub fn report_progress(&self, stage: &str, fraction: Option<f32>) -> Result<(), ExportError> {
        self.check_cancelled()?;
        self.options.report_progress(self.name, stage, fraction);
        self.check_cancelled()
    }

    /// Returns whether the output accepts separately named companion assets.
    pub fn supports_sidecars(&self) -> bool {
        self.sidecars.is_some()
    }

    /// Suggested portable stem for companion files relative to the primary asset.
    pub fn sidecar_stem(&self) -> &str {
        &self.sidecar_stem
    }

    /// Reserves a portable sibling filename unique within this export, ignoring ASCII case.
    ///
    /// The stem and extension are sanitized. The extension may have a leading dot or be empty.
    /// Reservations only affect naming. Call [`Self::stage_sidecar`] to supply the bytes.
    pub fn reserve_sidecar_name(&mut self, stem: &str, ext: &str) -> String {
        let stem = sanitize_stem(stem, 180);
        let ext = sanitize_component(ext.trim_start_matches('.'), 32);
        let suffix = if ext.is_empty() {
            String::new()
        } else {
            format!(".{ext}")
        };
        let mut name = format!("{stem}{suffix}");
        let mut ordinal = 2;
        loop {
            if !self.name.eq_ignore_ascii_case(&name)
                && let Entry::Vacant(entry) = self.sidecar_names.entry(name.to_ascii_lowercase())
            {
                entry.insert(SidecarName::Reserved);
                return name;
            }
            name = format!("{stem}_{ordinal}{suffix}");
            ordinal += 1;
        }
    }

    /// Records an unsupported representation in Lenient mode or rejects it in Strict mode.
    /// Within [`Self::check_projection_losses`], Strict mode defers rejection to the end of projection.
    pub fn warn_loss(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
    ) -> Result<(), ExportError> {
        if let Some(losses) = &mut self.projection_losses {
            if !losses.iter().any(|loss| loss.code == code) {
                losses.push(ExportDiagnostic::new(code, message));
            }
            return Ok(());
        }
        if self.mode() == ExportMode::Strict {
            return Err(ExportError::unsupported(code, message));
        }
        self.loss_occurred = true;
        self.record_diagnostic(ExportDiagnostic::new(code, message));
        Ok(())
    }

    /// Runs an in-memory projection and rejects its representation losses in Strict mode.
    ///
    /// Propagate the result before writing the primary asset. A successful Strict projection
    /// with losses returns an unsupported-feature error with the first loss code and one
    /// message per distinct code. Projection errors still propagate immediately.
    pub fn check_projection_losses<T>(
        &mut self,
        project: impl FnOnce(&mut Self) -> Result<T, ExportError>,
    ) -> Result<T, ExportError> {
        if self.mode() != ExportMode::Strict || self.projection_losses.is_some() {
            return project(self);
        }
        self.projection_losses = Some(Vec::new());
        let projected = project(self);
        let mut losses = self
            .projection_losses
            .take()
            .expect("projection loss collection is active")
            .into_iter();
        let projected = projected?;
        let Some(first) = losses.next() else {
            return Ok(projected);
        };
        let mut message = first.message;
        if !losses.as_slice().is_empty() {
            message.push_str(" (additional losses");
            for loss in losses {
                write!(message, "\n  [{}] {}", loss.code, loss.message)
                    .expect("writing to a string is infallible");
            }
            message.push_str("\n)");
        }
        Err(ExportError::unsupported(first.code, message))
    }

    /// Records an informational diagnostic without reporting representation loss.
    pub fn info(&mut self, code: &'static str, message: impl Into<String>) {
        let mut diagnostic = ExportDiagnostic::new(code, message);
        diagnostic.informational = true;
        self.record_diagnostic(diagnostic);
    }

    fn record_diagnostic(&mut self, diagnostic: ExportDiagnostic) {
        if !self.diagnostics_truncated {
            if self.seen_diagnostics.contains(&diagnostic) {
                return;
            }
            if self.diagnostics.len() < self.options.max_diagnostics() {
                self.seen_diagnostics.insert(diagnostic.clone());
                self.diagnostics.push(diagnostic);
            } else {
                self.diagnostics_truncated = true;
            }
        }
    }

    /// Stages a copy of the bytes under a unique portable ASCII filename.
    pub fn write_sidecar(&mut self, name: &str, bytes: &[u8]) -> Result<(), ExportError> {
        self.stage_sidecar(name, || bytes.to_vec())
    }

    /// Stages owned bytes under a unique portable ASCII filename.
    ///
    /// The closure runs only after the name, sidecar support, and cancellation checks pass.
    /// The filename may be reserved with [`Self::reserve_sidecar_name`] or supplied directly.
    pub fn stage_sidecar(
        &mut self,
        name: &str,
        bytes: impl FnOnce() -> Vec<u8>,
    ) -> Result<(), ExportError> {
        self.stage(name, || SidecarBytes::Owned(bytes()))
    }

    /// Stages a shared companion payload without copying its bytes.
    pub fn stage_shared_sidecar(
        &mut self,
        name: &str,
        bytes: SharedBytes,
    ) -> Result<(), ExportError> {
        self.stage(name, || SidecarBytes::Shared(bytes))
    }

    fn stage(
        &mut self,
        name: &str,
        bytes: impl FnOnce() -> SidecarBytes,
    ) -> Result<(), ExportError> {
        self.check_cancelled()?;
        if !is_portable_sidecar(name) || self.name.eq_ignore_ascii_case(name) {
            return Err(ExportError::invalid_data(format!(
                "invalid sidecar filename {name:?}"
            )));
        }
        let sidecars = self.sidecars.as_mut().ok_or_else(|| {
            ExportError::unsupported("export.sidecars", "this output requires a sidecar sink")
        })?;
        if self
            .sidecar_names
            .insert(name.to_ascii_lowercase(), SidecarName::Staged)
            == Some(SidecarName::Staged)
        {
            return Err(ExportError::invalid_data(format!(
                "duplicate sidecar filename {name:?}"
            )));
        }
        sidecars.push((name.to_owned(), bytes()));
        Ok(())
    }

    pub(crate) fn into_report(self, format: ExportFormatInfo) -> ExportReport {
        ExportReport {
            format,
            diagnostics: self.diagnostics,
            loss_occurred: self.loss_occurred,
            diagnostics_truncated: self.diagnostics_truncated,
            written_sidecars: self
                .sidecars
                .into_iter()
                .flatten()
                .map(|(name, _)| name)
                .collect(),
        }
    }

    pub(crate) fn into_assets_and_report(
        mut self,
        format: ExportFormatInfo,
        primary: Vec<u8>,
    ) -> (ExportedAssets, ExportReport) {
        let sidecars = self.sidecars.take().unwrap_or_default();
        let name = self.name;
        let mut report = self.into_report(format);
        report.written_sidecars = sidecars.iter().map(|(name, _)| name.clone()).collect();
        let assets = ExportedAssets::new(
            name,
            primary,
            sidecars
                .into_iter()
                .map(|(name, bytes)| (name, bytes.into_vec()))
                .collect(),
        );
        (assets, report)
    }
}
