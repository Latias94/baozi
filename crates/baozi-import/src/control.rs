use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::{AssetPath, ImportError, ImportErrorKind};

#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Gives callers a shared flag for APIs that accept cooperative cancellation.
    pub fn flag(&self) -> &AtomicBool {
        &self.0
    }

    pub(crate) fn check(&self) -> Result<(), ImportError> {
        if self.is_cancelled() {
            Err(ImportErrorKind::Cancelled.into())
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressEvent<'a> {
    pub stage: &'a str,
    pub fraction: Option<f32>,
    pub path: &'a AssetPath,
}

pub type ProgressCallback = dyn Fn(ProgressEvent<'_>) + Send + Sync;
