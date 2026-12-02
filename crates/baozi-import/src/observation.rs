use std::collections::HashMap;
use std::mem::size_of;

use crate::util::alloc::{try_reserve, try_reserve_map};
use crate::{AssetPath, ImportError, ImportLimits};

/// The outcome of attempting to access one asset during an import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AssetObservation {
    /// The file was successfully read or admitted for streaming.
    #[non_exhaustive]
    Loaded {
        /// Exact length of the admitted file, even when the plugin only reads a range.
        byte_len: u64,
    },
    /// The backend reported that the file did not exist.
    Missing,
    /// The asset could not be admitted, read, or used by its decoder.
    Failed,
}

impl AssetObservation {
    /// Records a file successfully read or admitted with its exact length in bytes.
    pub const fn loaded(byte_len: u64) -> Self {
        Self::Loaded { byte_len }
    }

    pub(crate) fn from_error(error: &ImportError) -> Self {
        if error.is_not_found() {
            Self::Missing
        } else {
            Self::Failed
        }
    }
}

/// A normalized asset path and the outcome recorded during an import.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ObservedAsset {
    /// Path in the backend's namespace.
    pub path: AssetPath,
    /// The observed access outcome.
    pub status: AssetObservation,
}

impl ObservedAsset {
    /// Creates an observation for a resolved path.
    pub const fn new(path: AssetPath, status: AssetObservation) -> Self {
        Self { path, status }
    }
}

#[derive(Default)]
pub(crate) struct ObservationLedger {
    rows: Vec<ObservedAsset>,
    index: HashMap<AssetPath, usize>,
    bytes: u64,
}

impl ObservationLedger {
    /// Returns the row index and whether a new row was inserted.
    pub(crate) fn begin(
        &mut self,
        path: &AssetPath,
        limit: u64,
    ) -> Result<(usize, bool), ImportError> {
        if let Some(&index) = self.index.get(path) {
            return Ok((index, false));
        }
        let bytes = self.bytes.saturating_add(row_bytes(path));
        ImportLimits::check_bytes("asset observation bytes", bytes, limit)?;
        try_reserve(&mut self.rows, 1, "asset observations")?;
        try_reserve_map(&mut self.index, 1, "asset observation index")?;
        let index = self.rows.len();
        self.index.insert(path.clone(), index);
        self.rows
            .push(ObservedAsset::new(path.clone(), AssetObservation::Failed));
        self.bytes = bytes;
        Ok((index, true))
    }

    pub(crate) fn discard_new(&mut self, index: usize) {
        // Opening is synchronous. A newly staged observation is still the last row.
        debug_assert_eq!(index + 1, self.rows.len());
        let row = self.rows.pop().expect("new observation is present");
        self.index.remove(&row.path);
        self.bytes -= row_bytes(&row.path);
    }

    pub(crate) fn record(&mut self, index: usize, status: AssetObservation) {
        let existing = &mut self.rows[index].status;
        if !matches!(*existing, AssetObservation::Loaded { .. })
            || matches!(status, AssetObservation::Loaded { .. })
        {
            *existing = status;
        }
    }

    pub(crate) fn status(&self, path: &AssetPath) -> Option<AssetObservation> {
        self.index.get(path).map(|&index| self.rows[index].status)
    }

    pub(crate) fn replace_status(&mut self, path: &AssetPath, status: AssetObservation) {
        if let Some(&index) = self.index.get(path) {
            self.rows[index].status = status;
        }
    }

    pub(crate) fn finish(self) -> Vec<ObservedAsset> {
        self.rows
    }
}

fn row_bytes(path: &AssetPath) -> u64 {
    let overhead = (size_of::<ObservedAsset>() + size_of::<(AssetPath, usize)>()) as u64;
    overhead.saturating_add((path.as_str().len() as u64).saturating_mul(2))
}
