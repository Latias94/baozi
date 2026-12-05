use std::{error, fmt};

use baozi_core::ValidationError;

/// A scene, pose, or layout could not be evaluated.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum EvalError {
    /// An index, sample, transform, or buffer layout was invalid for the operation.
    InvalidData(&'static str),
    /// The requested representation is outside the evaluator's supported inputs.
    Unsupported(&'static str),
    /// A calculation could not produce a finite result in the destination representation.
    NonFinite(&'static str),
    /// A buffer could not reserve enough capacity.
    Allocation,
    /// An operation observed a cancellation request.
    Cancelled,
    /// Evaluation would exceed the limit for the named resource.
    LimitExceeded(&'static str),
    /// No animation clip has the requested exact name.
    ClipNotFound(Box<str>),
    /// The requested numeric animation index is outside the scene's animation arena.
    ClipIndexOutOfRange {
        /// Requested zero-based clip index.
        index: usize,
        /// Number of animation clips in the scene.
        count: usize,
    },
    /// Multiple animation clips have the requested exact name.
    AmbiguousClipName(Box<str>),
    /// A Baozi scene invariant was violated.
    Validation(Box<ValidationError>),
}

impl EvalError {
    /// Returns a stable machine-readable code for the error kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidData(_) => "eval.invalid_data",
            Self::Unsupported(_) => "eval.unsupported",
            Self::NonFinite(_) => "eval.non_finite",
            Self::Allocation => "eval.allocation",
            Self::Cancelled => "eval.cancelled",
            Self::LimitExceeded(_) => "eval.limit_exceeded",
            Self::ClipNotFound(_) => "eval.clip_not_found",
            Self::ClipIndexOutOfRange { .. } => "eval.clip_index_out_of_range",
            Self::AmbiguousClipName(_) => "eval.ambiguous_clip_name",
            Self::Validation(_) => "eval.validation",
        }
    }
}

impl fmt::Display for EvalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidData(message) => write!(formatter, "invalid evaluation data: {message}"),
            Self::Unsupported(message) => write!(formatter, "unsupported evaluation: {message}"),
            Self::NonFinite(message) => write!(formatter, "non-finite evaluated {message}"),
            Self::Allocation => formatter.write_str("could not allocate an evaluation buffer"),
            Self::Cancelled => formatter.write_str("pose baking cancelled"),
            Self::LimitExceeded(resource) => write!(formatter, "{resource} limit exceeded"),
            Self::ClipNotFound(name) => write!(formatter, "animation clip {name:?} was not found"),
            Self::ClipIndexOutOfRange { index, count } => write!(
                formatter,
                "animation clip index {index} is out of range for {count} clips"
            ),
            Self::AmbiguousClipName(name) => write!(
                formatter,
                "multiple animation clips are named {name:?}; select one by index"
            ),
            Self::Validation(error) => error.fmt(formatter),
        }
    }
}

impl error::Error for EvalError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Validation(error) => Some(error.as_ref()),
            _ => None,
        }
    }
}

impl From<ValidationError> for EvalError {
    fn from(error: ValidationError) -> Self {
        match error {
            ValidationError::Cancelled => Self::Cancelled,
            error => Self::Validation(Box::new(error)),
        }
    }
}

impl From<std::collections::TryReserveError> for EvalError {
    fn from(_: std::collections::TryReserveError) -> Self {
        Self::Allocation
    }
}

const _: () = assert!(std::mem::size_of::<EvalError>() <= 24);
