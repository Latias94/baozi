//! Authorized native delivery of immutable session artifacts.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::SessionError;

/// Output location and collision policy for native artifact delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterializeSpec {
    /// Destination directory under [`crate::SessionControl::export_root`].
    pub output_dir: PathBuf,
    /// Replace existing files whose bytes differ from the requested artifacts.
    #[serde(default)]
    pub overwrite: bool,
}

/// Overall result of a materialization attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterializationStatus {
    /// All destinations contain the requested bytes.
    Complete,
    /// Delivery failed.
    Failed,
}

/// Outcome for an individual destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterializedFileOutcome {
    /// The artifact was installed at the destination.
    Written,
    /// The destination already contained the exact artifact bytes.
    AlreadyMatched,
    /// Delivery of this file failed or its published bytes were rolled back.
    Failed,
    /// The destination conflicted with a write or rollback.
    Conflict,
    /// Publication of this file was skipped after the attempt failed elsewhere.
    Skipped,
}

/// Result for a single artifact in the delivery request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterializedFileStatus {
    /// Relative artifact name supplied to the materialization operation.
    pub filename: String,
    /// Delivery outcome for this file.
    pub status: MaterializedFileOutcome,
}

/// Live delivery result associated with a session commit sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterializationReport {
    /// Commit sequence from which the artifacts were produced.
    pub commit_seq: u64,
    /// Overall delivery result.
    pub status: MaterializationStatus,
    /// Per-file results, when available.
    pub files: Vec<MaterializedFileStatus>,
    /// Delivery error, when the attempt failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<SessionError>,
}

impl MaterializationReport {
    /// Records a delivery error after the associated session commit became visible.
    pub fn failed(commit_seq: u64, error: &SessionError) -> Self {
        Self {
            commit_seq,
            status: MaterializationStatus::Failed,
            files: Vec::new(),
            error: Some(error.clone()),
        }
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod native;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) mod paths;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use native::{exclude_session_path, materialize, preflight_materialization};

#[cfg(not(all(feature = "fs", not(target_family = "wasm"))))]
mod unsupported {
    use std::path::{Path, PathBuf};

    use baozi_core::SharedBytes;

    use crate::{SessionControl, SessionError, SessionErrorKind};

    use super::{MaterializationReport, MaterializeSpec};

    /// Checks a destination against the session directory on filesystem hosts.
    pub fn exclude_session_path(
        _session_dir: &Path,
        _destination: &Path,
    ) -> Result<(), SessionError> {
        Err(unavailable())
    }

    /// Validates all requested destinations on filesystem hosts.
    pub fn preflight_materialization(
        _session_dir: Option<&Path>,
        _spec: &MaterializeSpec,
        _files: &[(String, SharedBytes)],
        _input_paths: &[PathBuf],
        _control: &SessionControl,
    ) -> Result<(), SessionError> {
        Err(unavailable())
    }

    /// Delivers an artifact bundle on filesystem hosts.
    pub fn materialize(
        _session_dir: Option<&Path>,
        _spec: &MaterializeSpec,
        _files: &[(String, SharedBytes)],
        _input_paths: &[PathBuf],
        _commit_seq: u64,
        _control: &SessionControl,
    ) -> Result<MaterializationReport, SessionError> {
        Err(unavailable())
    }

    fn unavailable() -> SessionError {
        SessionError::new(
            SessionErrorKind::UnsupportedFeature,
            "materialization requires filesystem support",
        )
    }
}

#[cfg(not(all(feature = "fs", not(target_family = "wasm"))))]
pub use unsupported::{exclude_session_path, materialize, preflight_materialization};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionErrorKind;

    #[test]
    fn a_failure_without_destinations_preserves_the_commit_sequence_and_error() {
        let error = SessionError::new(SessionErrorKind::Cancelled, "delivery cancelled");
        let report = MaterializationReport::failed(13, &error);
        assert_eq!(report.commit_seq, 13);
        assert_eq!(report.status, MaterializationStatus::Failed);
        assert_eq!(report.error.as_ref(), Some(&error));
        assert!(report.files.is_empty());
        assert_eq!(
            serde_json::from_slice::<MaterializationReport>(&serde_json::to_vec(&report).unwrap())
                .unwrap(),
            report,
        );
    }

    #[cfg(not(all(feature = "fs", not(target_family = "wasm"))))]
    #[test]
    fn materialization_requires_native_support() {
        let spec = MaterializeSpec {
            output_dir: PathBuf::from("output"),
            overwrite: true,
        };
        let control = crate::SessionControl::default();
        assert_eq!(
            preflight_materialization(None, &spec, &[], &[], &control)
                .unwrap_err()
                .kind,
            SessionErrorKind::UnsupportedFeature
        );
        assert_eq!(
            materialize(None, &spec, &[], &[], 1, &control)
                .unwrap_err()
                .kind,
            SessionErrorKind::UnsupportedFeature
        );
    }
}
