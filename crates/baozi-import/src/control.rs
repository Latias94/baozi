use crate::{AssetPath, CancellationToken, ImportError, ImportErrorKind};

pub(crate) fn check_cancelled(token: &CancellationToken) -> Result<(), ImportError> {
    if token.is_cancelled() {
        Err(ImportErrorKind::Cancelled.into())
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressEvent<'a> {
    pub stage: &'a str,
    pub fraction: Option<f32>,
    pub path: &'a AssetPath,
}

pub type ProgressCallback = dyn Fn(ProgressEvent<'_>) + Send + Sync;
