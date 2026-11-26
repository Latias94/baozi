use std::sync::atomic::{AtomicBool, Ordering};

use crate::{PostProcessError, PostProcessErrorKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostProcessDiagnostic {
    pub pass: &'static str,
    pub message: String,
}

pub struct PassContext<'a> {
    cancel: Option<&'a AtomicBool>,
    diagnostics: Vec<PostProcessDiagnostic>,
    max_diagnostics: usize,
}

impl<'a> PassContext<'a> {
    pub fn new(cancel: Option<&'a AtomicBool>) -> Self {
        Self {
            cancel,
            diagnostics: Vec::new(),
            max_diagnostics: 1024,
        }
    }

    pub fn with_max_diagnostics(mut self, max_diagnostics: usize) -> Self {
        self.max_diagnostics = max_diagnostics;
        self
    }

    pub fn check_cancelled(&self) -> Result<(), PostProcessError> {
        if self.cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            Err(PostProcessErrorKind::Cancelled.into())
        } else {
            Ok(())
        }
    }

    pub fn warn(&mut self, pass: &'static str, message: impl Into<String>) {
        if self.diagnostics.len() < self.max_diagnostics {
            self.diagnostics.push(PostProcessDiagnostic {
                pass,
                message: message.into(),
            });
        }
    }

    pub fn diagnostics(&self) -> &[PostProcessDiagnostic] {
        &self.diagnostics
    }

    pub fn into_diagnostics(self) -> Vec<PostProcessDiagnostic> {
        self.diagnostics
    }
}

impl Default for PassContext<'_> {
    fn default() -> Self {
        Self::new(None)
    }
}
