use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{CancellationToken, PostProcessError, PostProcessErrorKind};

/// A recoverable condition reported by a post-process pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostProcessDiagnostic {
    /// Name of the pass that reported the condition.
    pub pass: &'static str,
    /// Stable identifier for the condition. Defaults to the pass name.
    pub code: &'static str,
    /// Human-readable description of the condition.
    pub message: String,
}

impl fmt::Display for PostProcessDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "warning[{}]: {}", self.code, self.message)
    }
}

/// Progress reported at a pipeline pass boundary or at completion.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PostProcessProgress<'a> {
    /// Name of the upcoming pass, or `"complete"` at completion.
    pub pass: &'a str,
    /// Fraction of passes completed, in `0.0..=1.0`. `1.0` follows final scene validation.
    pub fraction: f32,
}

/// A synchronous observer for [`PostProcessProgress`] events.
pub type PostProcessProgressCallback<'a> = dyn Fn(PostProcessProgress<'_>) + Send + Sync + 'a;

/// Per-run cancellation, progress, and diagnostics for post-processing.
pub struct PassContext<'a> {
    cancel: Option<&'a AtomicBool>,
    cancellation: Option<CancellationToken>,
    progress: Option<&'a PostProcessProgressCallback<'a>>,
    diagnostics: Vec<PostProcessDiagnostic>,
    max_diagnostics: usize,
}

impl<'a> PassContext<'a> {
    /// Creates a context with an optional borrowed cancellation flag.
    pub fn new(cancel: Option<&'a AtomicBool>) -> Self {
        Self {
            cancel,
            cancellation: None,
            progress: None,
            diagnostics: Vec::new(),
            max_diagnostics: 1024,
        }
    }

    /// Installs a shared token. Either this token or the flag supplied to [`Self::new`] can cancel.
    pub fn with_cancellation(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    /// Borrows a callback for pipeline progress, delivered in execution order on the calling thread.
    ///
    /// The pipeline checks for cancellation immediately after each callback, including completion.
    pub fn with_progress(mut self, progress: &'a PostProcessProgressCallback<'a>) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Limits the number of diagnostics retained. The default is 1024.
    pub fn with_max_diagnostics(mut self, max_diagnostics: usize) -> Self {
        self.max_diagnostics = max_diagnostics;
        self
    }

    /// Returns a cancellation error when either cancellation source has been signalled.
    pub fn check_cancelled(&self) -> Result<(), PostProcessError> {
        if self.cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
        {
            Err(PostProcessErrorKind::Cancelled.into())
        } else {
            Ok(())
        }
    }

    /// Records a warning with the pass name as its diagnostic code.
    pub fn warn(&mut self, pass: &'static str, message: impl Into<String>) {
        self.warn_with_code(pass, pass, message);
    }

    /// Records a warning with an explicit diagnostic code, subject to the diagnostic limit.
    pub fn warn_with_code(
        &mut self,
        pass: &'static str,
        code: &'static str,
        message: impl Into<String>,
    ) {
        if self.diagnostics.len() < self.max_diagnostics {
            self.diagnostics.push(PostProcessDiagnostic {
                pass,
                code,
                message: message.into(),
            });
        }
    }

    /// Borrows the warnings retained so far, in emission order.
    pub fn diagnostics(&self) -> &[PostProcessDiagnostic] {
        &self.diagnostics
    }

    /// Returns the warnings retained by this context, in emission order.
    pub fn into_diagnostics(self) -> Vec<PostProcessDiagnostic> {
        self.diagnostics
    }

    pub(crate) fn report_progress(&self, pass: &str, fraction: f32) {
        if let Some(progress) = self.progress {
            progress(PostProcessProgress { pass, fraction });
        }
    }
}

impl Default for PassContext<'_> {
    fn default() -> Self {
        Self::new(None)
    }
}
