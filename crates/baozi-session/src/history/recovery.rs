use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use serde::{Deserialize, Serialize};

use crate::error::corrupt;
use crate::materialize::protection::InputProtection;
use crate::store::{GcReport, Maintenance, ObjectKind, Store, sha256_hex, valid_id};
use crate::{
    AssetLockManifest, LockedFileStatus, SessionArtifactRef, SessionControl, SessionError,
    SessionHead,
};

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
    control: &SessionControl,
) -> Result<BTreeSet<String>, SessionError> {
    Ok(mark_history(store, head, control)?.objects)
}

fn mark_history(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    control: &SessionControl,
) -> Result<Reachable, SessionError> {
    control.check()?;
    let public = &head.public;
    if !valid_id(&public.store_instance_id)
        || (public.commit_seq == 0) != public.head_commit.is_none()
        || (public.commit_seq == 0 && (public.recipe_rev.is_some() || !head.checkpoints.is_empty()))
    {
        return Err(corrupt(
            "invalid HEAD generation, sequence, or genesis state",
        ));
    }
    let mut reachable = Reachable::default();
    let mut revisions = BTreeSet::new();
    let mut output_sources = BTreeSet::new();
    let mut commits = BTreeMap::new();
    let mut undo_targets = Vec::new();
    let mut seq = public.commit_seq;
    let mut cursor = public.head_commit.clone();
    let mut child: Option<CommitRecord> = None;
    while let Some(id) = cursor.take() {
        control.check()?;
        let commit = load_commit(store, head, &id, seq)?;
        if seq == public.commit_seq && commit.recipe_rev != public.recipe_rev {
            return Err(corrupt(
                "HEAD and current commit disagree on recipe revision",
            ));
        }
        if let Some(child) = &child
            && child.action.is_checkpoint()
            && (child.recipe_rev != commit.recipe_rev
                || child.input_protection != commit.input_protection
                || child.workspace != commit.workspace
                || child.undo_target != commit.undo_target)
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
        reachable.objects.insert(id.clone());
        if let Some(workspace) = &commit.workspace {
            workspace.mark(store, &mut reachable.objects, control)?;
        }
        if let Some(id) = &commit.input_protection
            && reachable.objects.insert(id.clone())
        {
            store.read_json::<InputProtection>(ObjectKind::InputProtection, id)?;
        }
        if let Some(revision_id) = &commit.recipe_rev
            && revisions.insert(revision_id.clone())
        {
            reachable.objects.insert(revision_id.clone());
            let revision =
                super::read_revision(store, Some(revision_id))?.expect("present revision ID");
            if sha256_hex(revision.recipe_canonical_json.as_bytes()) != revision.recipe_digest {
                return Err(corrupt(
                    "recipe revision has inconsistent canonical JSON and digest",
                ));
            }
            reachable.assets(store, &revision.asset_lock, control)?;
        }
        for artifact in &commit.artifacts {
            control.check()?;
            output_sources.extend(artifact.source_revisions.iter().cloned());
            reachable.artifact(store, artifact, &public.store_instance_id, control)?;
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
    if seq != 0 {
        return Err(corrupt("commit or undo chain is incomplete"));
    }
    for (from, id) in &undo_targets {
        control.check()?;
        if commits.get(id).is_none_or(|(to, _)| to >= from) {
            return Err(corrupt("commit or undo chain is incomplete"));
        }
    }
    for id in output_sources {
        control.check()?;
        if !revisions.contains(&id) {
            return Err(corrupt(
                "a committed artifact refers to a recipe outside the history",
            ));
        }
    }
    for checkpoint in head.checkpoints.values() {
        control.check()?;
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
    verify_index(store, head, &commits, &mut reachable.objects, control)?;
    control.check()?;
    Ok(reachable)
}

#[derive(Default)]
struct Reachable {
    objects: BTreeSet<String>,
    payloads: BTreeMap<String, (ObjectKind, u64, String)>,
}

impl Reachable {
    fn payload(
        &mut self,
        store: &Maintenance<'_>,
        kind: ObjectKind,
        id: &str,
        byte_len: u64,
        sha256: &str,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        match self.payloads.entry(id.to_owned()) {
            Entry::Vacant(entry) => {
                store.verify_data(kind, id, byte_len, sha256, control)?;
                entry.insert((kind, byte_len, sha256.to_owned()));
                self.objects.insert(id.to_owned());
            }
            Entry::Occupied(entry) => {
                let (prior_kind, prior_len, prior_sha) = entry.get();
                if (*prior_kind, *prior_len, prior_sha.as_str()) != (kind, byte_len, sha256) {
                    return Err(corrupt("a CAS payload has inconsistent stored metadata"));
                }
            }
        }
        Ok(())
    }

    fn assets(
        &mut self,
        store: &Maintenance<'_>,
        lock: &AssetLockManifest,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        for asset in lock.assets.values() {
            control.check()?;
            for file in asset.files.values() {
                control.check()?;
                match (
                    file.status,
                    file.object_id.as_deref(),
                    file.byte_len,
                    file.sha256.as_deref(),
                ) {
                    (LockedFileStatus::Missing, None, None, None) => {}
                    (
                        LockedFileStatus::Present | LockedFileStatus::DecodeFailed,
                        Some(id),
                        Some(len),
                        Some(sha256),
                    ) => {
                        self.payload(store, ObjectKind::Asset, id, len, sha256, control)?;
                    }
                    _ => return Err(corrupt("asset lock has inconsistent payload metadata")),
                }
            }
        }
        Ok(())
    }

    fn artifact(
        &mut self,
        store: &Maintenance<'_>,
        artifact: &SessionArtifactRef,
        instance_id: &str,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        artifact.validate_handle(instance_id)?;
        artifact.verify_input_protection(store, &mut self.objects)?;
        self.payload(
            store,
            ObjectKind::Artifact,
            &artifact.object_id,
            artifact.byte_len,
            &artifact.sha256,
            control,
        )
    }
}

fn verify_index(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    commits: &BTreeMap<String, (u64, Option<String>)>,
    objects: &mut BTreeSet<String>,
    control: &SessionControl,
) -> Result<(), SessionError> {
    if let Some(index_id) = &head.receipt_index_object {
        objects.insert(index_id.clone());
    }
    let index = ReceiptIndex::load(store, head)?;
    let mut sequences = BTreeSet::new();
    for (request_id, entry) in &index.entries {
        control.check()?;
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

pub(crate) fn gc(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    control: &SessionControl,
) -> Result<GcReport, SessionError> {
    let mut reachable = mark_history(store, head, control)?;
    for artifact in store.pins(&head.public.store_instance_id)? {
        control.check()?;
        reachable.artifact(store, &artifact, &head.public.store_instance_id, control)?;
    }
    store.sweep(
        &head.public.store_instance_id,
        &reachable.objects,
        false,
        control,
    )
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
            swept: Some(gc(&maint, &head, control)?),
            head: head.public,
            recreated: false,
            durability_warning: None,
        });
    }
    reachable(&maint, &head, control)?;
    let instance_id = store.new_instance_id(&head.public.store_instance_id)?;
    rotate(&maint, &mut head, &instance_id, control)?;
    let objects = reachable(&maint, &head, control)?;
    control.check()?;
    let mut warning = guard.write_head(&head)?;
    // Prior objects may still be required for recovery when HEAD sync was unsuccessful.
    let mut swept = None;
    if warning.is_none() {
        match maint.sweep(&head.public.store_instance_id, &objects, true, control) {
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
            control.check()?;
            artifact.rotate(instance_id);
        }
        let rotated = store.put_json(ObjectKind::Commit, &record)?;
        parent = Some(rotated.clone());
        new_ids.insert(id, rotated);
    }
    for checkpoint in head.checkpoints.values_mut() {
        control.check()?;
        checkpoint.store_instance_id = instance_id.into();
        if let UndoTarget::Commit(id) = &mut checkpoint.target {
            *id = rotated_id(&new_ids, id)?;
        }
    }
    head.public.store_instance_id = instance_id.into();
    head.public.head_commit = parent;
    let index = ReceiptIndex::empty(&head.public);
    head.receipt_index_object = Some(store.put_json(ObjectKind::ReceiptIndex, &index)?);
    Ok(())
}

fn rotated_id(ids: &BTreeMap<String, String>, old: &str) -> Result<String, SessionError> {
    ids.get(old)
        .cloned()
        .ok_or_else(|| corrupt("unreachable target during generation recreation"))
}
