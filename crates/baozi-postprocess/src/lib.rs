#![forbid(unsafe_code)]
//! In-place geometry preparation for owned Baozi scenes.

mod context;
mod error;
pub mod passes;
mod pipeline;

pub use baozi_core::CancellationToken;
pub use context::{PassContext, PostProcessDiagnostic};
pub use error::{PostProcessError, PostProcessErrorKind};
pub use passes::*;
pub use pipeline::{Pipeline, PostProcessFlags, PostProcessPass};
