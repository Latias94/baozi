//! Synchronous, transactional authoring and artifact storage for Baozi recipes.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod artifact;
mod assets;
mod audit;
mod bounded_bytes;
mod build;
mod control;
mod diagnostics;
mod disk_recipe;
mod edit;
mod error;
mod history;
mod host;
mod materialize;
/// Mating declaration conversion and reconciliation through conditioning.
pub mod mating;
mod query;
mod receipt;
/// Metadata and JSON contracts for tools, edits, and modeling operations.
pub mod registry;
mod request;
mod revision;
mod session;
mod store;

pub use artifact::{
    ArtifactChunk, ArtifactChunkBytes, ArtifactReader, ArtifactRole, SessionArtifactRef,
};
pub use assets::*;
pub use baozi_core::CancellationToken;
pub use control::{SessionBudget, SessionControl};
pub use diagnostics::{
    ContactEndpoint, DeltaMode, DiagnosticId, DiagnosticSubject, Finding, FindingSeverity,
    GateFailure, cleanup_omission_severity,
};
pub use disk_recipe::*;
pub use edit::*;
pub use error::{SessionError, SessionErrorKind};
pub use history::{
    CheckpointRecord, CommitAction, CommitRecord, HistoryLogEntry, RecoveryReport, UndoTarget,
};
pub use host::*;
pub use materialize::*;
pub use receipt::SessionReceipt;
pub use request::*;
pub use revision::*;
pub use session::{BaselineEditPlan, Session};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use store::{FaultInjector, FaultPoint, FsStore};
pub use store::{GcReport, MemoryStore, ObjectKind, Store, object_id};
