use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::diagnostics::AuditSnapshot;
use crate::error::{corrupt, invalid};
use crate::materialize::protection::InputProtection;
use crate::store::{Maintenance, ObjectKind, valid_id};
use crate::{
    HistoryRequest, RecipeRevision, RevisionTarget, SessionArtifactRef, SessionError,
    SessionErrorKind, SessionHead, SessionReceipt,
};

mod recovery;
mod retention;

pub use recovery::RecoveryReport;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) use recovery::reachable;
pub(crate) use recovery::{gc, recover};
pub(crate) use retention::{
    ReceiptIndex, check_expected, check_request_id, head_conflict, request_digest,
};

/// The restore point for a logical undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum UndoTarget {
    /// Restore the empty session before the first content commit.
    Genesis,
    /// Restore the state at this reachable commit.
    Commit(String),
}

/// The action that published a commit on the physical history chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CommitAction {
    /// Applied one or more authoring operations.
    Edit,
    /// Created a named checkpoint.
    CheckpointCreate,
    /// Removed a named checkpoint.
    CheckpointDelete,
    /// Followed the logical undo chain.
    Undo,
    /// Restored an explicitly selected history state.
    Rollback,
}

impl CommitAction {
    fn is_checkpoint(self) -> bool {
        matches!(self, Self::CheckpointCreate | Self::CheckpointDelete)
    }
}

/// Immutable state recorded by each physical commit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitRecord {
    /// Generation in which this commit belongs.
    pub store_instance_id: String,
    /// Sequence assigned at publication time.
    pub commit_seq: u64,
    /// Immediately preceding physical commit, if any.
    pub parent_commit: Option<String>,
    /// State restored by the next logical undo, if available.
    pub undo_target: Option<UndoTarget>,
    /// Recipe revision at this point in history.
    pub recipe_rev: Option<String>,
    // Filesystem provenance belongs to each commit that observed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) input_protection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) workspace: Option<crate::disk_recipe::SavedWorkspace>,
    // Explicit binding intent for plans that did not capture a native workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) binding_intent: Option<BindingIntent>,
    /// Operation that created this commit.
    pub action: CommitAction,
    /// Artifacts produced by this commit.
    pub artifacts: Vec<SessionArtifactRef>,
    /// Build identity for the restored or compiled recipe.
    pub build_key: Option<String>,
    /// Optional message supplied with the mutation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub(crate) audit: Option<AuditSnapshot>,
}

/// Explicit disk-recipe binding mutation recorded on a commit without a captured workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BindingIntent {
    /// Explicitly clears any inherited disk-recipe binding.
    Clear,
    /// Explicitly sets the disk-recipe binding to a specific snapshot.
    Set(crate::DiskRecipeBinding),
}

/// Current target of a named checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointRecord {
    /// Store generation owning the checkpoint.
    pub store_instance_id: String,
    /// Point on the physical chain or genesis.
    pub target: UndoTarget,
    /// Sequence of the target, zero for genesis.
    pub commit_seq: u64,
    /// Optional checkpoint description.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HeadManifest {
    #[serde(flatten)]
    pub(crate) public: SessionHead,
    pub(crate) checkpoints: BTreeMap<String, CheckpointRecord>,
    pub(crate) receipt_index_object: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) disk_recipe: Option<crate::DiskRecipeBinding>,
}

impl HeadManifest {
    pub(crate) fn genesis(instance_id: String) -> Self {
        Self {
            public: SessionHead {
                store_instance_id: instance_id,
                commit_seq: 0,
                recipe_rev: None,
                head_commit: None,
            },
            checkpoints: BTreeMap::new(),
            receipt_index_object: None,
            disk_recipe: None,
        }
    }

    pub(crate) fn commit(
        &self,
        store: &Maintenance<'_>,
    ) -> Result<Option<CommitRecord>, SessionError> {
        self.public
            .head_commit
            .as_deref()
            .map(|id| load_commit(store, self, id, self.public.commit_seq))
            .transpose()
    }
}

pub(crate) fn load_commit(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    id: &str,
    expected_seq: u64,
) -> Result<CommitRecord, SessionError> {
    let record: CommitRecord = store.read_json(ObjectKind::Commit, id)?;
    if record.store_instance_id != head.public.store_instance_id
        || record.commit_seq != expected_seq
        || record.commit_seq == 0
        || (record.commit_seq == 1) != record.parent_commit.is_none()
    {
        return Err(corrupt(
            "commit generation, parent, or sequence contradicts HEAD",
        ));
    }
    if record
        .input_protection
        .as_deref()
        .is_some_and(|id| record.recipe_rev.is_none() || !valid_id(id))
    {
        return Err(corrupt("invalid commit input protection reference"));
    }
    Ok(record)
}

pub(crate) fn previous_content(
    store: &Maintenance<'_>,
    head: &HeadManifest,
) -> Result<UndoTarget, SessionError> {
    let mut seq = head.public.commit_seq;
    let mut cursor = head.public.head_commit.clone();
    while let Some(id) = cursor {
        let record = load_commit(store, head, &id, seq)?;
        if !record.action.is_checkpoint() {
            return Ok(UndoTarget::Commit(id));
        }
        seq -= 1;
        cursor = record.parent_commit;
    }
    if head.public.recipe_rev.is_none() {
        Ok(UndoTarget::Genesis)
    } else {
        Err(corrupt("a nonempty HEAD has no reachable content commit"))
    }
}

pub(crate) fn reachable_commit(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    target: &str,
) -> Result<CommitRecord, SessionError> {
    if !valid_id(target) {
        return Err(invalid("invalid commit ID"));
    }
    let mut seq = head.public.commit_seq;
    let mut cursor = head.public.head_commit.clone();
    while let Some(id) = cursor {
        let record = load_commit(store, head, &id, seq)?;
        if id == target {
            return Ok(record);
        }
        seq -= 1;
        cursor = record.parent_commit;
    }
    Err(SessionError::new(
        SessionErrorKind::NotFound,
        "commit is not reachable from HEAD",
    ))
}

pub(crate) fn find_revision(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    target: &RevisionTarget,
) -> Result<SelectedCommit, SessionError> {
    let id = match target {
        RevisionTarget::Genesis => None,
        RevisionTarget::Head => head.public.head_commit.as_deref(),
        RevisionTarget::Commit(id) => Some(id.as_str()),
        RevisionTarget::Checkpoint(name) => match &head
            .checkpoints
            .get(name)
            .ok_or_else(|| {
                SessionError::new(
                    SessionErrorKind::NotFound,
                    format!("unknown checkpoint {name:?}"),
                )
            })?
            .target
        {
            UndoTarget::Genesis => None,
            UndoTarget::Commit(id) => Some(id.as_str()),
        },
    };
    match id {
        Some(id) => Ok(SelectedCommit {
            id: Some(id.to_owned()),
            record: Some(reachable_commit(store, head, id)?),
        }),
        None => Ok(SelectedCommit {
            id: None,
            record: None,
        }),
    }
}

pub(crate) struct SelectedCommit {
    pub(crate) id: Option<String>,
    pub(crate) record: Option<CommitRecord>,
}

impl SelectedCommit {
    pub(crate) fn revision_id(&self) -> Option<&str> {
        self.record.as_ref()?.recipe_rev.as_deref()
    }
}

pub(crate) fn read_revision(
    store: &Maintenance<'_>,
    id: Option<&str>,
) -> Result<Option<RecipeRevision>, SessionError> {
    Ok(read_revision_with_inputs(store, id)?.map(|(revision, _)| revision))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionObject<R, P> {
    revision: R,
    input_protection: P,
}

pub(crate) fn encode_revision(revision: &RecipeRevision) -> Result<Vec<u8>, SessionError> {
    // Preserve the original object IDs for revisions that had no input protection.
    serde_json::to_vec(&RevisionObject {
        revision,
        input_protection: InputProtection::default(),
    })
    .map_err(invalid)
}

pub(crate) fn read_commit_revision(
    store: &Maintenance<'_>,
    commit: Option<&CommitRecord>,
) -> Result<Option<(RecipeRevision, InputProtection)>, SessionError> {
    let Some(commit) = commit else {
        return Ok(None);
    };
    let mut revision = read_revision_with_inputs(store, commit.recipe_rev.as_deref())?;
    if let Some((_, inputs)) = &mut revision
        && let Some(id) = &commit.input_protection
    {
        inputs.merge(store.read_json(ObjectKind::InputProtection, id)?);
    }
    Ok(revision)
}

pub(crate) fn read_revision_with_inputs(
    store: &Maintenance<'_>,
    id: Option<&str>,
) -> Result<Option<(RecipeRevision, InputProtection)>, SessionError> {
    let Some(id) = id else { return Ok(None) };
    let bytes = store.get_object(ObjectKind::RecipeRev, id)?;
    let wrapped = serde_json::from_slice::<
        RevisionObject<&serde_json::value::RawValue, InputProtection>,
    >(&bytes);
    let (bytes, protection) = match wrapped {
        Ok(stored) => (stored.revision.get().as_bytes(), stored.input_protection),
        Err(_) => (&*bytes, InputProtection::legacy()),
    };
    let revision: RecipeRevision = serde_json::from_slice(bytes)
        .map_err(|error| corrupt(format!("invalid revision object {id}: {error}")))?;
    Ok(Some((revision, protection)))
}

/// One physical commit returned by the history log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryLogEntry {
    /// CAS address of this commit record.
    pub commit_id: String,
    /// Physical commit sequence.
    pub commit_seq: u64,
    /// Content revision at this commit, if any.
    pub recipe_rev: Option<String>,
    /// Previous physical commit, if any.
    pub parent_commit: Option<String>,
    /// Target of a subsequent undo at this position.
    pub undo_target: Option<UndoTarget>,
    /// Operation that created this commit.
    pub action: CommitAction,
    /// Number of artifacts produced.
    pub artifact_count: usize,
    /// Optional message recorded at commit time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub(crate) fn query(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    request: HistoryRequest,
) -> Result<SessionReceipt, SessionError> {
    let mut receipt = SessionReceipt::new(head.public.clone());
    receipt.data = match request {
        HistoryRequest::Status {} => serde_json::json!({
            "undo_target": head.commit(store)?.and_then(|record| record.undo_target),
            "checkpoint_count": head.checkpoints.len(),
        }),
        HistoryRequest::CheckpointList {} => serde_json::json!({ "checkpoints": head.checkpoints }),
        HistoryRequest::Log { before, limit } => log(store, head, before, limit)?,
        _ => return Err(invalid("history operation requires a transaction")),
    };
    Ok(receipt)
}

fn log(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    before: Option<u64>,
    limit: usize,
) -> Result<serde_json::Value, SessionError> {
    if !(1..=1024).contains(&limit) {
        return Err(invalid("history limit must be between 1 and 1024"));
    }
    let mut rows = Vec::new();
    let mut seq = head.public.commit_seq;
    let mut cursor = head.public.head_commit.clone();
    let mut last = None;
    while let Some(id) = cursor {
        let commit = load_commit(store, head, &id, seq)?;
        if before.is_none_or(|before| seq < before) {
            rows.push(HistoryLogEntry {
                commit_id: id,
                commit_seq: seq,
                recipe_rev: commit.recipe_rev,
                parent_commit: commit.parent_commit.clone(),
                undo_target: commit.undo_target,
                action: commit.action,
                artifact_count: commit.artifacts.len(),
                message: commit.message,
            });
            if rows.len() == limit && commit.parent_commit.is_some() {
                last = Some(seq);
                break;
            }
        }
        seq -= 1;
        cursor = commit.parent_commit;
    }
    Ok(serde_json::json!({ "commits": rows, "next_before": last }))
}
