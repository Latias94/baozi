#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! In-place geometry preparation for owned Baozi scenes.
//!
//! The optional `parallel` feature lets a caller supply a Rayon pool through
//! `PassContext::with_thread_pool` for independent built-in geometry work. Results and diagnostics
//! are committed in serial order, and pipeline progress stays on the calling thread. Small
//! workloads and calls without a supplied pool run serially.

mod context;
mod error;
pub mod passes;
mod pipeline;
pub mod util;

pub use baozi_core::CancellationToken;
pub use context::{
    ArenaRemap, PassContext, PostProcessDiagnostic, PostProcessProgress,
    PostProcessProgressCallback,
};
pub use error::{PostProcessError, PostProcessErrorKind};
pub use passes::*;
pub use pipeline::{PassStage, Pipeline, PostProcessFlags, PostProcessPass};
