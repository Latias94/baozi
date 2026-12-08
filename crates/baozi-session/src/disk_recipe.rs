use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod native;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use native::DiskRecipeSnapshot;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) use native::ModuleWrite;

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
}
