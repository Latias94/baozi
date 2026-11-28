#![forbid(unsafe_code)]
//! Asset IO, format plugins, and the import lifecycle.

#[cfg(feature = "archive")]
mod archive;
mod context;
mod control;
mod diagnostic;
mod error;
mod format;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod fs;
pub mod io;
mod limits;
mod path;
mod registry;
pub mod util;

#[cfg(feature = "archive")]
pub use archive::ZipAssetIo;
pub use baozi_core::CancellationToken;
pub use context::ImportContext;
pub use control::{ProgressCallback, ProgressEvent};
pub use diagnostic::{Diagnostic, Severity, SourceLocation};
pub use error::{ImportError, ImportErrorKind, IoError};
pub use format::{FormatImporter, FormatInfo, ImportMode, MatchConfidence, SceneSummary};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use fs::{ExternalRefPolicy, FsAssetIo};
pub use io::{AssetHandle, AssetIo, AssetStream, MemoryAssetIo};
pub use limits::{ImportLimits, try_reserve};
pub use path::{AssetPath, PathError};
pub use registry::{FormatRegistry, ImportReport, Importer};
