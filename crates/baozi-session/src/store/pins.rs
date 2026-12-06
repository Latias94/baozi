use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{SessionArtifactRef, SessionError, SessionErrorKind};

use super::valid_id;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pin {
    pub(super) sequence: u64,
    pub(super) artifact: SessionArtifactRef,
}

impl Pin {
    pub(super) fn belongs_to(&self, instance_id: &str) -> bool {
        self.artifact.store_instance_id == instance_id
    }
}

pub(super) fn validate_artifact(
    artifact: &SessionArtifactRef,
    instance_id: &str,
) -> Result<(), SessionError> {
    if !valid_id(instance_id) {
        return Err(SessionError::new(
            SessionErrorKind::StoreCorrupted,
            "pin has an invalid store instance ID",
        ));
    }
    artifact.validate_handle(instance_id)
}

pub(super) fn updated_pins(
    current: &[Pin],
    instance_id: &str,
    artifacts: &[SessionArtifactRef],
    limit: usize,
) -> Result<Vec<Pin>, SessionError> {
    let mut sequence = current.last().map_or(0, |pin| pin.sequence);
    let mut requested = BTreeSet::new();
    let mut refreshed = Vec::new();
    for artifact in artifacts {
        validate_artifact(artifact, instance_id)?;
        if requested.insert(artifact.artifact_id.as_str()) {
            sequence = sequence.checked_add(1).ok_or_else(|| {
                SessionError::new(
                    SessionErrorKind::BudgetExceeded,
                    "ephemeral pin sequence exhausted",
                )
            })?;
            refreshed.push(Pin {
                sequence,
                artifact: artifact.clone(),
            });
        }
    }
    let mut updated: Vec<_> = current
        .iter()
        .filter(|pin| !requested.contains(pin.artifact.artifact_id.as_str()))
        .cloned()
        .chain(refreshed)
        .collect();
    let live_count = updated
        .iter()
        .filter(|pin| pin.belongs_to(instance_id))
        .count();
    let mut evict = live_count.saturating_sub(limit);
    updated.retain(|pin| {
        if evict > 0 && pin.belongs_to(instance_id) {
            evict -= 1;
            false
        } else {
            true
        }
    });
    Ok(updated)
}
