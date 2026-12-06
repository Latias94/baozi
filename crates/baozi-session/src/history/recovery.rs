use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::corrupt;
use crate::store::{GcReport, Maintenance, ObjectKind, Store, sha256_hex, valid_id};
use crate::{RecipeRevision, SessionControl, SessionError, SessionHead};

use super::{CommitRecord, HeadManifest, UndoTarget, load_commit, retention::ReceiptIndex};

/// Outcome of validating or recreating a store generation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryReport {
    /// Head after the operation.
    pub head: SessionHead,
    /// Whether a new generation was published.
    pub recreated: bool,
    /// Cleanup outcome when it could be performed safely.
    pub swept: Option<GcReport>,
    /// Post-publication warning, including failed cleanup or directory sync.
    pub durability_warning: Option<String>,
}

pub(crate) fn reachable(
    store: &Maintenance<'_>,
    head: &HeadManifest,
) -> Result<BTreeSet<String>, SessionError> {
    let public = &head.public;
    if !valid_id(&public.store_instance_id)
        || (public.commit_seq == 0) != public.head_commit.is_none()
        || (public.commit_seq == 0
            && (public.recipe_rev.is_some()
                || !head.checkpoints.is_empty()
                || head.receipt_index_object.is_some()))
    {
        return Err(corrupt(
            "invalid HEAD generation, sequence, or genesis state",
        ));
    }
    let mut objects = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    let mut output_sources = BTreeSet::new();
    let mut commits = BTreeMap::new();
    let mut undo_targets = Vec::new();
    let mut seq = public.commit_seq;
    let mut cursor = public.head_commit.clone();
    let mut child: Option<CommitRecord> = None;
    while let Some(id) = cursor.take() {
        let commit = load_commit(store, head, &id, seq)?;
        if seq == public.commit_seq && commit.recipe_rev != public.recipe_rev {
            return Err(corrupt(
                "HEAD and current commit disagree on recipe revision",
            ));
        }
        if let Some(child) = &child
            && child.action.is_checkpoint()
            && (child.recipe_rev != commit.recipe_rev || child.undo_target != commit.undo_target)
        {
            return Err(corrupt("checkpoint commit altered content history"));
        }
        if commit.audit.as_ref().is_some_and(|audit| {
            audit.recipe_rev != commit.recipe_rev || !valid_id(&audit.profile_key)
        }) {
            return Err(corrupt(
                "commit audit does not identify its recipe revision",
            ));
        }
        objects.insert(id.clone());
        if let Some(revision_id) = &commit.recipe_rev
            && revisions.insert(revision_id.clone())
        {
            objects.insert(revision_id.clone());
            let revision: RecipeRevision = store.read_json(ObjectKind::RecipeRev, revision_id)?;
            if sha256_hex(revision.recipe_canonical_json.as_bytes()) != revision.recipe_digest {
                return Err(corrupt(
                    "recipe revision has inconsistent canonical JSON and digest",
                ));
            }
            for asset_id in revision.asset_lock.object_ids() {
                if objects.insert(asset_id.to_owned()) {
                    store.get_object(ObjectKind::Asset, asset_id)?;
                }
            }
        }
        for artifact in &commit.artifacts {
            artifact.validate_handle(&public.store_instance_id)?;
            output_sources.extend(artifact.source_revisions.iter().cloned());
            if objects.insert(artifact.object_id.clone()) {
                store.artifact_chunk(
                    &artifact.object_id,
                    artifact.byte_len,
                    &artifact.sha256,
                    0,
                    0,
                )?;
            }
        }
        if let Some(UndoTarget::Commit(undo_id)) = &commit.undo_target {
            undo_targets.push((seq, undo_id.clone()));
        }
        commits.insert(id, (seq, commit.recipe_rev.clone()));
        seq -= 1;
        cursor.clone_from(&commit.parent_commit);
        child = Some(commit);
    }
    if child.is_some_and(|first| {
        first.action.is_checkpoint() && (first.recipe_rev.is_some() || first.undo_target.is_some())
    }) {
        return Err(corrupt("genesis checkpoint created a content state"));
    }
    if seq != 0
        || undo_targets
            .iter()
            .any(|(from, id)| commits.get(id).is_none_or(|(to, _)| to >= from))
    {
        return Err(corrupt("commit or undo chain is incomplete"));
    }
    if !output_sources.is_subset(&revisions) {
        return Err(corrupt(
            "a committed artifact refers to a recipe outside the history",
        ));
    }
    for checkpoint in head.checkpoints.values() {
        let seq = match &checkpoint.target {
            UndoTarget::Genesis => Some(0),
            UndoTarget::Commit(id) => commits.get(id).map(|(seq, _)| *seq),
        };
        if checkpoint.store_instance_id != public.store_instance_id
            || seq != Some(checkpoint.commit_seq)
        {
            return Err(corrupt(
                "checkpoint is not reachable in this store generation",
            ));
        }
    }
    verify_index(store, head, &commits, &mut objects)?;
    Ok(objects)
}

fn verify_index(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    commits: &BTreeMap<String, (u64, Option<String>)>,
    objects: &mut BTreeSet<String>,
) -> Result<(), SessionError> {
    if let Some(index_id) = &head.receipt_index_object {
        objects.insert(index_id.clone());
    }
    let index = ReceiptIndex::load(store, head)?;
    let mut sequences = BTreeSet::new();
    for (request_id, entry) in &index.entries {
        if super::retention::check_request_id(request_id).is_err()
            || !valid_id(&entry.request_digest)
            || !sequences.insert(entry.commit_seq)
        {
            return Err(corrupt(
                "receipt index contains an invalid request or duplicate sequence",
            ));
        }
        let (seq, rev) = commits
            .get(&entry.commit_id)
            .ok_or_else(|| corrupt("receipt target is unreachable"))?;
        if entry.commit_seq != *seq {
            return Err(corrupt("receipt index sequence disagrees with its commit"));
        }
        if let Some(receipt_id) = &entry.receipt_object {
            objects.insert(receipt_id.clone());
            let receipt = entry.read_receipt(store, &head.public, receipt_id)?;
            let commit = load_commit(store, head, &entry.commit_id, *seq)?;
            if receipt.head.recipe_rev != *rev || receipt.artifacts != commit.artifacts {
                return Err(corrupt("receipt disagrees with its published commit"));
            }
        }
    }
    Ok(())
}

pub(crate) fn gc(store: &Maintenance<'_>, head: &HeadManifest) -> Result<GcReport, SessionError> {
    let mut objects = reachable(store, head)?;
    for artifact in store.pins(&head.public.store_instance_id)? {
        artifact.validate_handle(&head.public.store_instance_id)?;
        if objects.insert(artifact.object_id.clone()) {
            store.artifact_chunk(
                &artifact.object_id,
                artifact.byte_len,
                &artifact.sha256,
                0,
                0,
            )?;
        }
    }
    store.sweep(&head.public.store_instance_id, &objects, false)
}

pub(crate) fn recover(
    store: &Store,
    recreate: bool,
    control: &SessionControl,
) -> Result<RecoveryReport, SessionError> {
    let maint = store.maint(true, control)?;
    let guard = maint.commit(true, control)?;
    let mut head = guard.read_head()?;
    if !recreate {
        return Ok(RecoveryReport {
            swept: Some(gc(&maint, &head)?),
            head: head.public,
            recreated: false,
            durability_warning: None,
        });
    }
    reachable(&maint, &head)?;
    let instance_id = store.new_instance_id()?;
    rotate(&maint, &mut head, &instance_id, control)?;
    let objects = reachable(&maint, &head)?;
    control.check()?;
    let mut warning = guard.write_head(&head)?;
    // Prior objects may still be required for recovery when HEAD sync was unsuccessful.
    let mut swept = None;
    if warning.is_none() {
        match maint.sweep(&head.public.store_instance_id, &objects, true) {
            Ok(report) => swept = Some(report),
            Err(error) => warning = Some(format!("generation published, cleanup failed: {error}")),
        }
    }
    Ok(RecoveryReport {
        head: head.public,
        recreated: true,
        swept,
        durability_warning: warning,
    })
}

fn rotate(
    store: &Maintenance<'_>,
    head: &mut HeadManifest,
    instance_id: &str,
    control: &SessionControl,
) -> Result<(), SessionError> {
    let mut history = Vec::new();
    let mut seq = head.public.commit_seq;
    let mut cursor = head.public.head_commit.clone();
    while let Some(id) = cursor.take() {
        control.check()?;
        let record = load_commit(store, head, &id, seq)?;
        seq -= 1;
        cursor.clone_from(&record.parent_commit);
        history.push((id, record));
    }
    let mut new_ids = BTreeMap::new();
    let mut parent = None;
    for (id, mut record) in history.into_iter().rev() {
        control.check()?;
        record.store_instance_id = instance_id.into();
        record.parent_commit = parent;
        if let Some(UndoTarget::Commit(undo_id)) = &mut record.undo_target {
            *undo_id = rotated_id(&new_ids, undo_id)?;
        }
        for artifact in &mut record.artifacts {
            artifact.rotate(instance_id);
        }
        let rotated = store.put_json(ObjectKind::Commit, &record)?;
        parent = Some(rotated.clone());
        new_ids.insert(id, rotated);
    }
    for checkpoint in head.checkpoints.values_mut() {
        checkpoint.store_instance_id = instance_id.into();
        if let UndoTarget::Commit(id) = &mut checkpoint.target {
            *id = rotated_id(&new_ids, id)?;
        }
    }
    head.public.store_instance_id = instance_id.into();
    head.public.head_commit = parent;
    head.receipt_index_object = None;
    Ok(())
}

fn rotated_id(ids: &BTreeMap<String, String>, old: &str) -> Result<String, SessionError> {
    ids.get(old)
        .cloned()
        .ok_or_else(|| corrupt("unreachable target during generation recreation"))
}
