use crate::{AssetPath, CancellationToken, ImportError, ImportErrorKind};

pub(crate) fn check_cancelled(token: &CancellationToken) -> Result<(), ImportError> {
    if token.is_cancelled() {
        Err(ImportErrorKind::Cancelled.into())
    } else {
        Ok(())
    }
}

/// A progress update associated with an import stage and source asset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressEvent<'a> {
    /// Name of the stage reporting progress.
    pub stage: &'a str,
    /// Fraction completed, when the stage knows its total work.
    pub fraction: Option<f32>,
    /// Primary source asset for the import.
    pub path: &'a AssetPath,
}

/// A thread-safe callback invoked with progress updates during an import.
pub type ProgressCallback = dyn Fn(ProgressEvent<'_>) + Send + Sync;
