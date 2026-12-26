use std::path::PathBuf;

use baozi_model::recipe::text::TextError;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{GateFailure, SessionHead, SessionReceipt};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod native;
mod tree;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) use native::{
    Capture, DiskWrite, SourceBatch, TreeBase, disk_changed, entry_name, pending, reconcile,
    relative_path, workspace,
};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use native::{DiskRecipeObservation, DiskRecipeSnapshot};
pub(crate) use tree::SavedWorkspace;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) use tree::WorkspaceTree;

/// Local recipe entry and most recently verified disk contents for an attached store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskRecipeBinding {
    /// Absolute canonical path of the entry file.
    pub entry: PathBuf,
    /// SHA-256 over the sorted relative source paths and contents, or empty until resynchronized.
    pub fingerprint: String,
    /// CLI parameter overrides supplied when the source was bound.
    pub params: Vec<(String, String)>,
    /// Root-relative import IDs from the last verified graph, with `/` separators.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_paths: Vec<String>,
    /// Canonical relative paths explicitly authored by module edits, including unused modules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub written_paths: Vec<String>,
}

/// A located failure in BZI source submitted to a session or observed on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskRecipeDiagnostic {
    /// File relative to the entry directory, embedded module ID, or `<recipe>` for inline source.
    pub file: String,
    /// One-based source line, when known.
    pub line: Option<usize>,
    /// One-based source column, when known.
    pub column: Option<usize>,
    /// Stable code reported by the text compiler or assigned by the disk observer.
    pub code: &'static str,
    /// Parse failure reported by the text compiler.
    pub message: String,
}

impl DiskRecipeDiagnostic {
    pub(crate) fn from_text_error(file: &str, error: TextError) -> Self {
        Self {
            file: error.module_id().unwrap_or(file).to_owned(),
            line: error.position.map(|position| position.line),
            column: error.position.map(|position| position.column),
            code: error.code().unwrap_or("bzi.syntax_error"),
            message: error.error.message,
        }
    }

    /// Reports rejected disk input against the unchanged session head.
    pub fn into_receipt(self, head: SessionHead, fingerprint: &str) -> SessionReceipt {
        let mut receipt = SessionReceipt::new(head);
        self.reject(&mut receipt);
        receipt.data["disk_fingerprint"] = json!(fingerprint);
        receipt
    }

    pub(crate) fn reject(self, receipt: &mut SessionReceipt) {
        let location = match (self.line, self.column) {
            (Some(line), Some(column)) => format!("{}:{line}:{column}", self.file),
            _ => self.file.clone(),
        };
        receipt.gate_failures.push(GateFailure::new(
            self.code,
            format!("{location}: {}", self.message),
        ));
        receipt.code = Some(self.code.into());
        receipt.data = json!({"diagnostics": [self]});
    }
}
