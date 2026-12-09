use crate::audit::Evaluation;
use crate::error::invalid;
use crate::history::{
    find_revision, load_commit, previous_content, reachable_commit, read_revision,
};
use crate::{
    ChangedParts, CheckpointRecord, CommitAction, CommitRecord, HistoryRequest, RecipeRevision,
    SessionError, SessionErrorKind, SessionReceipt, UndoTarget,
};

use super::Candidate;

impl Evaluation<'_, '_> {
    pub(super) fn history_edit(
        &self,
        request: &HistoryRequest,
        previous: Option<&CommitRecord>,
        receipt: &mut SessionReceipt,
    ) -> Result<Candidate, SessionError> {
        let mut checkpoints = self.head.checkpoints.clone();
        let (action, restore, undo_target) = match request {
            HistoryRequest::CheckpointCreate {
                name,
                note,
                overwrite,
                ..
            } => {
                if name.is_empty()
                    || name.len() > 256
                    || name.contains('\0')
                    || note.as_ref().is_some_and(|note| note.len() > 4096)
                {
                    return Err(invalid("invalid checkpoint name or note size"));
                }
                let exists = checkpoints.contains_key(name);
                if exists && !overwrite {
                    return Err(invalid(format!("checkpoint {name:?} already exists")));
                }
                if !exists && checkpoints.len() >= self.budget.max_checkpoints {
                    return Err(SessionError::new(
                        SessionErrorKind::BudgetExceeded,
                        "checkpoint budget exceeded",
                    ));
                }
                let target = self
                    .head
                    .public
                    .head_commit
                    .clone()
                    .map_or(UndoTarget::Genesis, UndoTarget::Commit);
                checkpoints.insert(
                    name.clone(),
                    CheckpointRecord {
                        store_instance_id: self.head.public.store_instance_id.clone(),
                        target,
                        commit_seq: self.head.public.commit_seq,
                        note: note.clone(),
                    },
                );
                (
                    CommitAction::CheckpointCreate,
                    previous.cloned(),
                    previous.and_then(|commit| commit.undo_target.clone()),
                )
            }
            HistoryRequest::CheckpointDelete { name, .. } => {
                checkpoints.remove(name).ok_or_else(|| {
                    SessionError::new(
                        SessionErrorKind::NotFound,
                        format!("unknown checkpoint {name:?}"),
                    )
                })?;
                (
                    CommitAction::CheckpointDelete,
                    previous.cloned(),
                    previous.and_then(|commit| commit.undo_target.clone()),
                )
            }
            HistoryRequest::Undo { .. } => {
                let target = previous
                    .and_then(|commit| commit.undo_target.as_ref())
                    .ok_or_else(|| {
                        SessionError::new(
                            SessionErrorKind::NotFound,
                            "there is no earlier logical undo state",
                        )
                    })?;
                let restore = match target {
                    UndoTarget::Genesis => None,
                    UndoTarget::Commit(id) => Some(reachable_commit(self.store, self.head, id)?),
                };
                let undo_target = restore
                    .as_ref()
                    .and_then(|commit| commit.undo_target.clone());
                (CommitAction::Undo, restore, undo_target)
            }
            HistoryRequest::Redo { .. } => {
                let undo_target = previous_content(self.store, self.head)?;
                let undone = match &undo_target {
                    UndoTarget::Genesis => None,
                    UndoTarget::Commit(id) => Some(reachable_commit(self.store, self.head, id)?),
                };
                let (id, seq) = undone
                    .filter(|commit| commit.action == CommitAction::Undo)
                    .and_then(|commit| commit.parent_commit.map(|id| (id, commit.commit_seq - 1)))
                    .ok_or_else(|| {
                        SessionError::new(SessionErrorKind::NotFound, "there is no undo to redo")
                    })?;
                let restore = load_commit(self.store, self.head, &id, seq)?;
                (CommitAction::Rollback, Some(restore), Some(undo_target))
            }
            HistoryRequest::Rollback { target, .. } => {
                let selected = find_revision(self.store, self.head, target)?;
                let undo_target = previous_content(self.store, self.head)?;
                (CommitAction::Rollback, selected.record, Some(undo_target))
            }
            _ => return Err(invalid("read-only history action cannot publish a commit")),
        };
        let recipe_rev = restore
            .as_ref()
            .and_then(|commit| commit.recipe_rev.clone());
        if action == CommitAction::Undo || action == CommitAction::Rollback {
            let before: Option<RecipeRevision> =
                read_revision(self.store, self.head.public.recipe_rev.as_deref())?;
            let after: Option<RecipeRevision> = read_revision(self.store, recipe_rev.as_deref())?;
            receipt.changed_parts = Some(ChangedParts::between(
                before.as_ref(),
                after.as_ref(),
                &self.budget.model,
            )?);
        }
        receipt.build_key = restore.as_ref().and_then(|commit| commit.build_key.clone());
        let (input_protection, audit, workspace) = restore
            .map(|commit| (commit.input_protection, commit.audit, commit.workspace))
            .unwrap_or_default();
        if let Some(audit) = &audit {
            audit.list_in(
                receipt,
                previous.and_then(|commit| commit.audit.as_ref()),
                self.head.public.recipe_rev.as_deref(),
            );
        }
        Ok(Candidate {
            action,
            recipe_rev,
            input_protection,
            undo_target,
            audit,
            checkpoints,
            delivery: None,
            workspace,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            disk_write: None,
        })
    }
}
