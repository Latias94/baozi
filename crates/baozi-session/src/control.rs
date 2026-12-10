use std::{path::PathBuf, time::Duration};

use baozi_model::recipe::text::{EXTENDED_MAX_TOTAL_LOOP_ITERATIONS, TextParseBudget};
use baozi_model::{ModelBudget, recipe::TemplateBudget};

use crate::{CancellationToken, SessionError, SessionErrorKind};

/// Host-side resource limits, independent of caller-authored verification settings.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SessionBudget {
    /// Maximum size of an encoded request, including inline data.
    pub max_request_bytes: usize,
    /// Maximum ordered edit operations in one request.
    pub max_edit_ops: usize,
    /// Maximum cumulative bytes captured in external asset snapshots.
    pub max_asset_bytes: usize,
    /// Maximum number of observed files across external references.
    pub max_asset_files: usize,
    /// Maximum cumulative generated payload bytes in an edit or standalone build.
    pub max_artifact_bytes: usize,
    /// Maximum number of artifact files in an edit or standalone build.
    pub max_artifacts: usize,
    /// Maximum bytes of decoded textures used by a preview or visual comparison.
    pub max_preview_texture_bytes: usize,
    /// Maximum named checkpoints retained in a store generation.
    pub max_checkpoints: usize,
    /// Maximum receipts retaining a full response.
    pub max_retained_receipts: usize,
    /// Maximum additional idempotency tombstones.
    pub max_idempotency_tombstones: usize,
    /// Maximum retained standalone build pins.
    pub max_ephemeral_pins: usize,
    /// Budget used by recipe parsing and compilation.
    pub model: ModelBudget,
    /// Additional budget for recipe template expansion.
    pub templates: TemplateBudget,
    pub(crate) extended_loop_iterations: Option<usize>,
}

impl Default for SessionBudget {
    fn default() -> Self {
        Self {
            max_request_bytes: 16 * 1024 * 1024,
            max_edit_ops: 256,
            max_asset_bytes: 256 * 1024 * 1024,
            max_asset_files: 4096,
            max_artifact_bytes: 256 * 1024 * 1024,
            max_artifacts: 128,
            max_preview_texture_bytes: 64 * 1024 * 1024,
            max_checkpoints: 1024,
            max_retained_receipts: 1024,
            max_idempotency_tombstones: 16_384,
            max_ephemeral_pins: 64,
            model: ModelBudget::default(),
            templates: TemplateBudget::default(),
            extended_loop_iterations: None,
        }
    }
}

impl SessionBudget {
    /// Opts into the extended total static loop iteration ceiling, capped at 32,768.
    ///
    /// Default sessions retain the legacy 4,096 total-loop cap unless this method is called.
    #[must_use]
    pub fn with_extended_loop_budget(mut self, max_total_loop_iterations: usize) -> Self {
        self.extended_loop_iterations =
            Some(max_total_loop_iterations.min(EXTENDED_MAX_TOTAL_LOOP_ITERATIONS));
        self
    }

    /// Builds the BZI text parse budget corresponding to this session budget.
    #[must_use]
    pub fn text_parse_budget(&self) -> TextParseBudget {
        let base = TextParseBudget::for_model(&self.model);
        match self.extended_loop_iterations {
            Some(limit) => base.with_extended_loop_budget(limit),
            None => base,
        }
    }
}

/// Host authority and cooperative control for a single call.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SessionControl {
    /// Disallows committing changes, persisting new artifacts, or materializing files.
    pub read_only: bool,
    /// Signals cancellation during lock waits, compilation, and delivery.
    pub cancellation: CancellationToken,
    /// Maximum time spent waiting to acquire each lock.
    pub lock_timeout: Duration,
    /// Authorized native asset root, if host asset access is enabled.
    pub asset_root: Option<PathBuf>,
    /// Authorized native output root, if host materialization is enabled.
    pub export_root: Option<PathBuf>,
    /// Additional protected source paths known to the caller's host.
    pub input_paths: Vec<PathBuf>,
}

impl Default for SessionControl {
    fn default() -> Self {
        Self {
            read_only: false,
            cancellation: CancellationToken::new(),
            lock_timeout: Duration::from_secs(10),
            asset_root: None,
            export_root: None,
            input_paths: Vec::new(),
        }
    }
}

impl SessionControl {
    /// Returns a structured cancellation error when the token has been signalled.
    pub fn check(&self) -> Result<(), SessionError> {
        if self.cancellation.is_cancelled() {
            return Err(SessionError::new(
                SessionErrorKind::Cancelled,
                "operation cancelled",
            ));
        }
        Ok(())
    }
}
