#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! In-place geometry preparation for owned Baozi scenes.

mod context;
mod error;
pub mod passes;
mod pipeline;
pub mod util;

pub use baozi_core::CancellationToken;
pub use context::{
    PassContext, PostProcessDiagnostic, PostProcessProgress, PostProcessProgressCallback,
};
pub use error::{PostProcessError, PostProcessErrorKind};
pub use passes::*;
pub use pipeline::{PassStage, Pipeline, PostProcessFlags, PostProcessPass};
