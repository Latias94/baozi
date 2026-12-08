use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod native;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use native::{DiskRecipeDiagnostic, DiskRecipeObservation, DiskRecipeSnapshot};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) use native::{ModulePreparation, ModuleWrite};

/// Local recipe entry and most recently absorbed disk contents for an attached store.
/// This marker records the disk observation independently of history navigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskRecipeBinding {
    /// Absolute canonical path of the entry file.
    pub entry: PathBuf,
    /// SHA-256 over the sorted relative source paths and contents.
    pub fingerprint: String,
    /// CLI parameter overrides supplied when the source was bound.
    pub params: Vec<(String, String)>,
    /// Root-relative import IDs from the last verified graph, with `/` separators.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_paths: Vec<String>,
}
