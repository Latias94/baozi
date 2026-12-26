use std::path::Path;

use crate::error::corrupt;
use crate::history::{HeadManifest, ReceiptIndex, load_commit};
use crate::store::Maintenance;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use crate::{EditRequest, SessionControl};
use crate::{
    RecipeRevision, SessionError, SessionErrorKind, SessionHead, SessionReceipt, SessionRequest,
};

use super::{EditAnnotations, EditResolver};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(super) fn use_workspace_asset_root(edit: &mut EditRequest, control: &SessionControl) {
    if edit.asset_ingest.is_none() && control.asset_root.is_some() {
        edit.asset_ingest = Some(crate::AssetIngest {
            asset_root: control.asset_root.clone(),
            ..Default::default()
        });
    }
}

pub(super) fn resolve_edit_plan<'a>(
    request: &mut SessionRequest,
    revision: Option<&RecipeRevision>,
    resolve: &EditResolver<'_, 'a>,
) -> Result<EditAnnotations<'a>, SessionError> {
    let SessionRequest::Edit(edit) = request else {
        unreachable!("only edit operations are resolved from a baseline");
    };
    let plan = resolve(revision)?;
    edit.ops = plan.ops;
    edit.import_policy = plan.import_policy;
    Ok(EditAnnotations {
        legacy_replay_policy: plan.legacy_replay_policy,
        format_recipe_error: plan.format_recipe_error,
        disk_recipe: plan.disk_recipe,
    })
}

pub(super) fn prior_head(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    commit_id: &str,
    commit_seq: u64,
) -> Result<SessionHead, SessionError> {
    if commit_seq > head.public.commit_seq {
        return Err(corrupt("receipt index sequence is ahead of HEAD"));
    }
    let commit = load_commit(store, head, commit_id, commit_seq)?;
    let commit_seq = commit.commit_seq - 1;
    let recipe_rev = commit
        .parent_commit
        .as_deref()
        .map(|id| load_commit(store, head, id, commit_seq).map(|parent| parent.recipe_rev))
        .transpose()?
        .flatten();
    Ok(SessionHead {
        store_instance_id: commit.store_instance_id,
        commit_seq,
        recipe_rev,
        head_commit: commit.parent_commit,
    })
}

pub(super) fn replay_direct(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    index: &ReceiptIndex,
    id: &str,
    digest: &str,
    authorized: Option<&Path>,
) -> Result<Option<SessionReceipt>, SessionError> {
    if authorized.is_some() && index.entries.contains_key(id) {
        check_binding(store, head, index, id, authorized)?;
    }
    index.replay(store, &head.public, id, digest)
}

pub(super) fn check_binding(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    index: &ReceiptIndex,
    id: &str,
    requested: Option<&Path>,
) -> Result<(), SessionError> {
    let entry = &index.entries[id];
    let original = load_commit(store, head, &entry.commit_id, entry.commit_seq)?;
    if original
        .workspace
        .as_ref()
        .map(|tree| tree.binding.entry.as_path())
        .or(original.binding_entry.as_deref())
        != requested
    {
        return Err(intent_conflict());
    }
    Ok(())
}

pub(super) fn intent_conflict() -> SessionError {
    SessionError::new(
        SessionErrorKind::IdempotencyConflict,
        "request_id already identifies a different intent",
    )
}
