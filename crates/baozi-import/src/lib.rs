#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Asset IO, format plugins, and the import lifecycle.

#[cfg(feature = "archive")]
mod archive;
mod budget;
mod context;
mod control;
mod diagnostic;
mod error;
mod format;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod fs;
pub mod io;
mod limits;
mod observation;
mod options;
mod path;
mod registry;
mod report;
pub mod util;

#[cfg(feature = "archive")]
pub use archive::ZipAssetIo;
pub use baozi_core::CancellationToken;
pub use budget::{ByteReservation, DecodeBudget, SharedByteBudget};
pub use context::ImportContext;
pub use control::{ProgressCallback, ProgressEvent};
pub use diagnostic::{Diagnostic, DiagnosticSubject, Severity, SourceLocation};
pub use error::{ImportError, ImportErrorKind, IoError};
pub use format::MatchConfidence as ProbeConfidence;
pub use format::{
    AssetDependency, DependencyKind, FormatImporter, FormatInfo, ImportMode, MatchConfidence,
    ProbeInput, SceneSummary,
};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use fs::{ExternalRefPolicy, FsAssetIo};
pub use io::{AssetHandle, AssetIo, AssetStream, MemoryAssetIo};
pub use limits::ImportLimits;
pub use observation::{AssetObservation, ObservedAsset};
pub use options::{
    CustomPropertiesOptions, GltfStrictPreset, ImageLoadPolicy, ImportOption, ImportOptions,
};
pub use path::{AssetPath, PathError};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
pub use rayon::{ThreadPool, ThreadPoolBuilder};
pub use registry::{FormatProbe, FormatRegistry, Importer};
pub use report::ImportReport;
