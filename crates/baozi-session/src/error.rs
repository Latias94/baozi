use serde::{Deserialize, Serialize};

/// Stable, machine-readable session failure categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SessionErrorKind {
    /// The request has invalid fields or targets.
    InvalidRequest,
    /// The recipe could not be parsed or its references are invalid.
    InvalidRecipe,
    /// Compilation failed.
    CompileFailed,
    /// Scene conditioning or verification failed.
    ValidationFailed,
    /// An exporter could not produce the requested representation.
    ExportFailed,
    /// The requested operation or plugin is unavailable in this host.
    UnsupportedFeature,
    /// A read-only call requested a write.
    ReadOnly,
    /// The requested action observed cooperative cancellation.
    Cancelled,
    /// A contended lock exceeded its wait allowance.
    LockTimeout,
    /// A host or operation resource limit was exceeded.
    BudgetExceeded,
    /// A filesystem or synchronization operation failed.
    Io,
    /// The store layout, identity, or object graph failed validation.
    StoreCorrupted,
    /// The requested compare-and-swap baseline differed from the current head.
    HeadConflict,
    /// The target or handle belongs to an earlier store generation.
    StoreInstanceMismatch,
    /// A request ID already names a different intent.
    IdempotencyConflict,
    /// The request was committed and its full receipt has expired.
    IdempotencyExpired,
    /// The expected asset lock differs from the observed snapshot.
    AssetLockMismatch,
    /// A plugin requested an unregistered dependency of a locked asset.
    UnpinnedAssetAccess,
    /// The requested revision no longer has an attached template.
    TemplateDetached,
    /// The requested item could not be found in this generation.
    NotFound,
    /// An external path lies in an excluded directory or aliases an input.
    PathExcluded,
    /// An external file conflicted with a planned write or conditional rollback.
    MaterializationConflict,
}

impl SessionErrorKind {
    /// Returns the stable code used in the JSON contract.
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidRecipe => "invalid_recipe",
            Self::CompileFailed => "compile_failed",
            Self::ValidationFailed => "validation_failed",
            Self::ExportFailed => "export_failed",
            Self::UnsupportedFeature => "unsupported_feature",
            Self::ReadOnly => "read_only",
            Self::Cancelled => "cancelled",
            Self::LockTimeout => "lock_timeout",
            Self::BudgetExceeded => "budget_exceeded",
            Self::Io => "io",
            Self::StoreCorrupted => "store_corrupted",
            Self::HeadConflict => "head_conflict",
            Self::StoreInstanceMismatch => "store_instance_mismatch",
            Self::IdempotencyConflict => "idempotency_conflict",
            Self::IdempotencyExpired => "idempotency_expired",
            Self::AssetLockMismatch => "asset_lock_mismatch",
            Self::UnpinnedAssetAccess => "unpinned_asset_access",
            Self::TemplateDetached => "template_detached",
            Self::NotFound => "not_found",
            Self::PathExcluded => "path_excluded",
            Self::MaterializationConflict => "materialization_conflict",
        }
    }
}

/// A structured failure encountered while executing a session request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[error("{code}: {message}", code = .kind.code())]
#[non_exhaustive]
pub struct SessionError {
    /// Stable machine-readable category.
    pub kind: SessionErrorKind,
    /// Human-readable cause of the failure.
    pub message: String,
    /// Original sequence for a request whose receipt has expired.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_commit_seq: Option<u64>,
    /// Original commit ID for a request whose receipt has expired.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_commit_id: Option<String>,
    #[serde(skip)]
    pub(crate) bzi_diagnostic: Option<Box<crate::DiskRecipeDiagnostic>>,
}

impl SessionError {
    /// Creates an error with the given code and message.
    pub fn new(kind: SessionErrorKind, message: impl std::fmt::Display) -> Self {
        Self {
            kind,
            message: message.to_string(),
            original_commit_seq: None,
            original_commit_id: None,
            bzi_diagnostic: None,
        }
    }

    /// Returns the stable failure code.
    pub const fn code(&self) -> &'static str {
        self.kind.code()
    }
}

impl From<std::io::Error> for SessionError {
    fn from(error: std::io::Error) -> Self {
        Self::new(SessionErrorKind::Io, error)
    }
}

pub(crate) fn invalid(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRequest, message)
}

pub(crate) fn corrupt(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::StoreCorrupted, message)
}

pub(crate) fn eval_error(error: baozi_eval::EvalError) -> SessionError {
    use baozi_eval::EvalError;
    let kind = match error {
        EvalError::Cancelled => SessionErrorKind::Cancelled,
        EvalError::LimitExceeded(_) | EvalError::Allocation => SessionErrorKind::BudgetExceeded,
        _ => SessionErrorKind::ValidationFailed,
    };
    SessionError::new(kind, error)
}
