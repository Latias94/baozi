#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! In-place geometry preparation for owned Baozi scenes.
//!
//! The optional `parallel` feature lets a caller supply a Rayon pool through
//! `PassContext::with_thread_pool` for independent native pass work. Results and diagnostics are
//! committed in serial order, and pipeline progress stays on the calling thread. Small workloads,
//! calls without a supplied pool, and WebAssembly targets run serially.

mod context;
mod error;
pub mod passes;
mod pipeline;
pub mod png;
pub mod util;

pub use baozi_core::CancellationToken;
pub use context::{
    ArenaEdit, ArenaRemap, PassContext, PostProcessBudget, PostProcessDiagnostic,
    PostProcessDiagnosticSubject, PostProcessProgress, PostProcessProgressCallback,
    PostProcessReport, Severity,
};
pub use error::{PostProcessError, PostProcessErrorKind};
pub use passes::*;
pub use pipeline::{PassStage, Pipeline, PostProcessFlags, PostProcessPass};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
pub use rayon::{ThreadPool, ThreadPoolBuilder};
