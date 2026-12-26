//! Write-ahead record for workspace files. COMMIT protects its complete lifetime.
use std::fs;
use std::path::{Path, PathBuf};

use baozi_model::recipe::text::FsModuleResolver;
use serde::{Deserialize, Serialize};

use super::{
    disk_changed, read_bytes,
    write::{Target, install, stage_module},
};
use crate::error::corrupt;
use crate::history::{HeadManifest, load_commit};
use crate::materialize::paths::{NativeRoot, link_metadata};
use crate::store::{
    Maintenance, ObjectKind,
    disk_paths::{TempFile, sync_dir},
    object_id, read_record, sha256_hex, stage_record,
};
use crate::{SessionControl, SessionError, SessionHead};

const NAME: &str = "PUBLISH.json";

pub(crate) fn pending(store: &Path) -> Result<bool, SessionError> {
    Ok(link_metadata(&store.join(NAME))?.is_some())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PublishJournal {
    old_head: SessionHead,
    target_head: SessionHead,
    files: Vec<FileRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRecord {
    relative_path: String,
    // Sibling basenames, never independently resolved paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    staged_path: Option<String>,
    backup_path: Option<String>,
    expected_before_sha256: Option<String>,
    expected_after_sha256: Option<String>,
    after_object: Option<String>,
    max_len: usize,
}

impl PublishJournal {
    pub(super) fn new(old_head: &SessionHead, target_head: &SessionHead) -> Self {
        Self {
            old_head: old_head.clone(),
            target_head: target_head.clone(),
            files: Vec::new(),
        }
    }

    pub(super) fn push(
        &mut self,
        relative_path: String,
        staged: Option<&TempFile>,
        backup: Option<&TempFile>,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) {
        let basename = |file: &TempFile| {
            file.path()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        };
        self.files.push(FileRecord {
            relative_path,
            staged_path: staged.map(basename),
            backup_path: backup.map(basename),
            expected_before_sha256: before.map(sha256_hex),
            expected_after_sha256: after.map(sha256_hex),
            // All after images are already original or current RecipeSource objects.
            after_object: after.map(|bytes| object_id(ObjectKind::RecipeSource, bytes)),
            max_len: before
                .map_or(0, <[u8]>::len)
                .max(after.map_or(0, <[u8]>::len)),
        });
    }

    pub(super) fn persist(
        &self,
        store: &Path,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        stage_record(store, NAME, self, control)?.rename(&store.join(NAME))?;
        sync_dir(store)
    }
}

pub(super) fn finish(store: &Path) -> Result<(), SessionError> {
    fs::remove_file(store.join(NAME))?;
    sync_dir(store)
}

pub(crate) fn reconcile(
    maint: &Maintenance<'_>,
    store: &Path,
    head: &HeadManifest,
    control: &SessionControl,
) -> Result<(), SessionError> {
    let journal: PublishJournal = read_record(&store.join(NAME), control)?;
    let forward = head.public == journal.target_head;
    if !forward && head.public != journal.old_head {
        return Err(corrupt(
            "unfinished workspace publication does not match HEAD",
        ));
    }
    let target = &journal.target_head;
    let id = target
        .head_commit
        .as_deref()
        .ok_or_else(|| corrupt("missing publication commit"))?;
    let commit = load_commit(maint, head, id, target.commit_seq)?;
    if commit.parent_commit != journal.old_head.head_commit
        || target.commit_seq.checked_sub(1) != Some(journal.old_head.commit_seq)
        || target.store_instance_id != journal.old_head.store_instance_id
        || target.store_instance_id != head.public.store_instance_id
    {
        return Err(corrupt("invalid workspace publication lineage"));
    }
    let tree = commit
        .workspace
        .ok_or_else(|| corrupt("missing publication workspace"))?;
    let root = tree
        .binding
        .entry
        .parent()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| corrupt("invalid publication root"))?;
    let files = FsModuleResolver::new(root);
    let grant = NativeRoot::new(root)?;
    let mut cleanup_files = Vec::new();
    let mut failure = None;
    for record in &journal.files {
        control.check()?;
        let path = root.join(&record.relative_path);
        let backup = record.temp_sibling(&path, record.backup_path.as_deref())?;
        let staged = record.temp_sibling(&path, record.staged_path.as_deref())?;
        let result = record
            .apply(
                maint,
                &grant,
                &files,
                forward,
                backup.as_deref(),
                staged.as_deref(),
                control,
            )
            .map_err(|mut error| {
                error
                    .message
                    .push_str(&format!("; recovering {}", path.display()));
                if let Some(backup) = &backup {
                    error
                        .message
                        .push_str(&format!("; backup retained at {}", backup.display()));
                }
                error
            });
        if let Err(error) = result {
            // A conflicting sibling must not prevent recovery of the remaining files.
            failure.get_or_insert(error);
        }
        if let Some(backup) = backup {
            cleanup_files.push(backup);
        }
        if let Some(staged) = staged {
            cleanup_files.push(staged);
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    // Confirm the visible HEAD even if its original directory sync failed.
    sync_dir(store)?;
    finish(store)?;
    for path in cleanup_files {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

impl FileRecord {
    fn temp_sibling(
        &self,
        path: &Path,
        name: Option<&str>,
    ) -> Result<Option<PathBuf>, SessionError> {
        let Some(name) = name else {
            return Ok(None);
        };
        let mut parts = name.split('.');
        if parts.next() != Some("")
            || parts.next() != Some("baozi-module")
            || parts.next().and_then(|p| p.parse::<u32>().ok()).is_none()
            || parts.next().and_then(|p| p.parse::<u64>().ok()).is_none()
            || parts.next() != Some("tmp")
            || parts.next().is_some()
        {
            return Err(corrupt("invalid publication backup name"));
        }
        Ok(Some(path.with_file_name(name)))
    }

    #[allow(clippy::too_many_arguments)]
    fn apply(
        &self,
        maint: &Maintenance<'_>,
        grant: &NativeRoot,
        files: &FsModuleResolver,
        forward: bool,
        backup: Option<&Path>,
        staged: Option<&Path>,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let target = Target::canonical(files, &self.relative_path)?;
        let path = target.path();
        let parent = path.parent().expect("module parent");
        let (wanted, other) = if forward {
            (&self.expected_after_sha256, &self.expected_before_sha256)
        } else {
            (&self.expected_before_sha256, &self.expected_after_sha256)
        };
        let observe = || -> Result<_, SessionError> {
            let metadata = grant.metadata(path)?;
            if metadata
                .as_ref()
                .is_some_and(|m| !m.is_file() || m.len() > self.max_len as u64)
            {
                return Err(disk_changed());
            }
            metadata
                .map(|_| read_bytes(path, self.max_len, control).map(|b| sha256_hex(&b)))
                .transpose()
        };
        let current = observe()?;
        if &current == wanted {
            return sync_dir(parent);
        }
        if &current != other {
            // A non-atomic hard-link fallback copy creating a new file can be interrupted
            // mid-copy before its staged sibling is cleaned up. Accept a verified prefix of
            // the staged after image so recovery can complete cleanly in either direction.
            let interrupted_copy = self.expected_before_sha256.is_none()
                && current.is_some()
                && staged.is_some_and(|staged_file| {
                    let Some(expected_after) = self.expected_after_sha256.as_deref() else {
                        return false;
                    };
                    let Some(after_id) = self.after_object.as_deref() else {
                        return false;
                    };
                    let Ok(Some(meta)) = grant.metadata(staged_file) else {
                        return false;
                    };
                    if !meta.is_file() || meta.len() > self.max_len as u64 {
                        return false;
                    }
                    let Ok(staged_bytes) = read_bytes(staged_file, self.max_len, control) else {
                        return false;
                    };
                    if sha256_hex(&staged_bytes) != expected_after {
                        return false;
                    }
                    let Ok(after_obj) = maint.get_object(ObjectKind::RecipeSource, after_id) else {
                        return false;
                    };
                    if after_obj.as_ref() != staged_bytes.as_slice() {
                        return false;
                    }
                    read_bytes(path, self.max_len, control)
                        .is_ok_and(|partial| after_obj.as_ref().starts_with(&partial))
                });
            if !interrupted_copy {
                return Err(disk_changed());
            }
        }
        let next = if let Some(expected) = wanted {
            let (bytes, permissions) = if forward {
                let id = self
                    .after_object
                    .as_deref()
                    .ok_or_else(|| corrupt("missing publication source"))?;
                (
                    maint.get_object(ObjectKind::RecipeSource, id)?.to_vec(),
                    grant.metadata(path)?,
                )
            } else {
                let backup = backup.ok_or_else(|| corrupt("missing publication backup"))?;
                (
                    read_bytes(backup, self.max_len, control)?,
                    grant.metadata(backup)?,
                )
            };
            if sha256_hex(&bytes) != *expected {
                return Err(corrupt("workspace recovery bytes changed"));
            }
            Some(stage_module(path, permissions.as_ref(), &bytes, control)?)
        } else {
            None
        };
        if observe()? != current {
            return Err(disk_changed());
        }
        install(next, path, current.is_some())?;
        sync_dir(parent)
    }
}
