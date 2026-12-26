use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use baozi_model::recipe::text::FsModuleResolver;

use super::journal::{self, PublishJournal};
use super::{WorkspaceTree, disk_changed, read_bytes, relative_path};
use crate::materialize::paths::{
    NativeRoot, canonical_destination, is_link, link_metadata, path_key, same_identity,
    validate_components,
};
use crate::store::disk_paths::{TempFile, sync_dir};
use crate::{EditOp, SessionControl, SessionError, SessionErrorKind, error::invalid};

pub(crate) struct SourceBatch {
    pub(crate) overlay: BTreeMap<PathBuf, String>,
    pub(crate) written: BTreeSet<String>,
    pub(crate) write: DiskWrite,
}

impl SourceBatch {
    pub(crate) fn new(
        files: &FsModuleResolver,
        ops: &[EditOp],
        limit: usize,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        let mut batch = Self {
            overlay: BTreeMap::new(),
            written: BTreeSet::new(),
            write: DiskWrite::new(files, limit)?,
        };
        let mut destinations = BTreeSet::new();
        let mut remaining = limit;
        for op in ops {
            let EditOp::WriteModule { path, content } = op else {
                return Err(invalid("batch write_module operations together"));
            };
            let target = Target::resolve(files, path.strip_prefix("./").unwrap_or(path))?;
            if !destinations.insert(path_key(&target.path)) {
                return Err(invalid(format!("duplicate write_module target {path:?}")));
            }
            remaining = remaining.checked_sub(content.len()).ok_or_else(|| {
                SessionError::new(
                    SessionErrorKind::BudgetExceeded,
                    "module batch exceeds the recipe source budget",
                )
            })?;
            batch
                .written
                .insert(relative_path(files.root_dir(), &target.path)?);
            batch.overlay.insert(target.path.clone(), content.clone());
            batch
                .write
                .add(target, Some(content.as_bytes()), true, control)?;
        }
        Ok(batch)
    }
}

pub(super) struct Target {
    id: String,
    path: PathBuf,
    metadata: Option<fs::Metadata>,
}

impl Target {
    pub(super) fn resolve(files: &FsModuleResolver, id: &str) -> Result<Self, SessionError> {
        let excluded = |message: &str| {
            SessionError::new(SessionErrorKind::PathExcluded, format!("{id}: {message}"))
        };
        if !is_bzi(Path::new(id))
            || id.contains(['\\', ':'])
            || id.chars().any(char::is_control)
            || id.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(excluded(
                "expected a relative .bzi file inside the recipe directory",
            ));
        }
        validate_components(Path::new(id))?;
        let root = files.root_dir();
        if fs::canonicalize(root)? != root {
            return Err(excluded("recipe directory changed"));
        }
        let requested = root.join(id);
        let path = canonical_destination(&requested).map_err(|err| excluded(&err.to_string()))?;
        if !path.starts_with(root) || !is_bzi(&path) {
            return Err(excluded(
                "module must resolve to a .bzi file inside the recipe directory",
            ));
        }
        let parent = path.parent().expect("module parent");
        if fs::canonicalize(parent).as_deref().ok() != Some(parent) || !parent.is_dir() {
            return Err(excluded("module parent must be a canonical directory"));
        }
        let metadata = link_metadata(&path).map_err(|error| excluded(&error.to_string()))?;
        if metadata
            .as_ref()
            .is_some_and(|metadata| is_link(metadata) || !metadata.is_file())
        {
            return Err(excluded("module target is not a regular file"));
        }
        Ok(Self {
            id: id.into(),
            path,
            metadata,
        })
    }

    pub(super) fn canonical(files: &FsModuleResolver, id: &str) -> Result<Self, SessionError> {
        let target = Self::resolve(files, id)?;
        if target.path != files.root_dir().join(id) {
            return Err(SessionError::new(
                SessionErrorKind::PathExcluded,
                format!("{id}: saved module path now redirects to another file"),
            ));
        }
        Ok(target)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
    pub(super) fn exists(&self) -> bool {
        self.metadata.is_some()
    }
}

fn is_bzi(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bzi"))
}

pub(crate) struct DiskWrite {
    files: FsModuleResolver,
    root: NativeRoot,
    changes: BTreeMap<PathBuf, Change>,
    before_bytes: usize,
    aliases: BTreeMap<String, String>,
    limit: usize,
}

struct Change {
    target: Target,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
}

pub(crate) enum TreeBase<'a> {
    Edit(&'a [u8]),
    History(Option<&'a WorkspaceTree>),
}

impl DiskWrite {
    pub(crate) fn new(files: &FsModuleResolver, limit: usize) -> Result<Self, SessionError> {
        Ok(Self {
            files: files.clone(),
            root: NativeRoot::new(files.root_dir())?,
            changes: BTreeMap::new(),
            before_bytes: 0,
            aliases: BTreeMap::new(),
            limit,
        })
    }

    fn add(
        &mut self,
        target: Target,
        after: Option<&[u8]>,
        allow_change: bool,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let before = target
            .exists()
            .then(|| {
                read_bytes(
                    &target.path,
                    self.limit.saturating_sub(self.before_bytes),
                    control,
                )
            })
            .transpose()?;
        if !allow_change && before.as_deref() != after {
            return Err(disk_changed());
        }
        self.before_bytes += before.as_ref().map_or(0, Vec::len);
        self.changes.insert(
            target.path.clone(),
            Change {
                target,
                before,
                after: after.map(<[u8]>::to_vec),
            },
        );
        Ok(())
    }

    pub(crate) fn include_tree(
        &mut self,
        tree: &WorkspaceTree,
        base: TreeBase<'_>,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let entry = &tree.binding.entry;
        self.aliases.clone_from(&tree.aliases);
        for (path, bytes) in &tree.sources {
            let target = Target::canonical(&self.files, path)?;
            if let Some(change) = self.changes.get_mut(&target.path) {
                if change.after.as_deref() != Some(bytes) {
                    return Err(disk_changed());
                }
                continue;
            }
            let is_entry = target.path == *entry;
            let destination = target.path.clone();
            self.add(
                target,
                Some(bytes),
                is_entry || matches!(base, TreeBase::History(_)),
                control,
            )?;
            let before = self.changes[&destination].before.as_deref();
            match base {
                TreeBase::Edit(entry_before) if is_entry && before != Some(entry_before) => {
                    return Err(disk_changed());
                }
                TreeBase::History(current)
                    if !is_entry
                        && current.is_none_or(|tree| !tree.sources.contains_key(path))
                        && before.is_some()
                        && before != Some(bytes)
                        && before
                            != tree.originals.get(path).and_then(|bytes| bytes.as_deref()) =>
                {
                    return Err(disk_changed());
                }
                _ => {}
            }
        }
        Ok(())
    }

    // Validate the very bytes that Change::check will compare again at install time.
    // A broken entry must not hide a valid unsaved edit in a sibling module.
    pub(crate) fn protect_history(
        &mut self,
        current: &WorkspaceTree,
        budget: &crate::SessionBudget,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        use baozi_model::recipe::text::format_source_bzi_with_control;
        let entry = &current.binding.entry;
        // An unused, explicitly authored module can be deleted without breaking the graph.
        // A missing imported file, in contrast, is a repairable broken graph.
        for id in &current.binding.written_paths {
            let path = self.files.root_dir().join(id);
            let exists = match self.changes.get(&path) {
                Some(change) => change.before.is_some(),
                None => path.try_exists()?,
            };
            if exists != current.sources.contains_key(id)
                && !current
                    .binding
                    .module_paths
                    .iter()
                    .any(|import| current.aliases.get(import).unwrap_or(import) == id)
            {
                return Err(disk_changed());
            }
        }
        for (id, committed) in &current.sources {
            let path = self.files.root_dir().join(id);
            if !self.changes.contains_key(&path) {
                if !path.try_exists()? {
                    continue;
                }
                let target = Target::canonical(&self.files, id)?;
                self.add(target, None, true, control)?;
                let change = self.changes.get_mut(&path).expect("captured path");
                change.after.clone_from(&change.before);
            }
            let Some(before) = self.changes[&path]
                .before
                .as_ref()
                .filter(|bytes| *bytes != committed)
            else {
                continue;
            };
            let Ok(source) = std::str::from_utf8(before) else {
                continue;
            };
            let validation = if &path == entry {
                super::Capture::new(&self.files, budget, control)
                    .parse(source, &current.binding.params, budget)
                    .map(|_| ())
            } else {
                format_source_bzi_with_control(
                    source,
                    &budget.model,
                    &budget.text_parse_budget(),
                    crate::revision::bzi_control(control),
                )
                .map(|_| ())
            };
            control.check()?;
            match validation {
                Ok(()) => return Err(disk_changed()),
                Err(error) => {
                    crate::DiskRecipeDiagnostic::from_disk_error(id, error, control)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn watch_entry(
        &mut self,
        entry: &Path,
        before: &[u8],
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let name = relative_path(self.files.root_dir(), entry)?;
        self.add(
            Target::canonical(&self.files, &name)?,
            Some(before),
            false,
            control,
        )
    }

    pub(crate) fn preserve_originals(&self, tree: &mut WorkspaceTree) -> Result<(), SessionError> {
        let mut remaining = self.limit;
        for before in tree.originals.values().flatten() {
            remaining = remaining
                .checked_sub(before.len())
                .ok_or_else(originals_budget)?;
        }
        for change in self
            .changes
            .values()
            .filter(|change| change.before != change.after)
        {
            let id = relative_path(self.files.root_dir(), &change.target.path)?;
            if let std::collections::btree_map::Entry::Vacant(entry) = tree.originals.entry(id) {
                remaining = remaining
                    .checked_sub(change.before.as_ref().map_or(0, Vec::len))
                    .ok_or_else(originals_budget)?;
                entry.insert(change.before.clone());
            }
        }
        Ok(())
    }

    pub(crate) fn restore_extras(
        &mut self,
        current: Option<&WorkspaceTree>,
        wanted: &WorkspaceTree,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let absent: BTreeSet<_> = wanted
            .binding
            .written_paths
            .iter()
            .filter(|path| !wanted.sources.contains_key(*path))
            .collect();
        let paths: BTreeSet<_> = current
            .into_iter()
            .flat_map(|tree| tree.originals.keys())
            .chain(absent.iter().copied())
            .filter(|path| !wanted.sources.contains_key(*path))
            .collect();
        for id in paths {
            if !self
                .files
                .root_dir()
                .join(id)
                .parent()
                .is_some_and(Path::exists)
            {
                continue;
            }
            let target = Target::canonical(&self.files, id)?;
            let must_be_absent = absent.contains(id);
            let known = current.and_then(|tree| tree.sources.get(id));
            if !target.exists() || known.is_none() {
                if must_be_absent {
                    self.add(target, None, false, control)?;
                }
                continue;
            }
            let current_bytes = read_bytes(
                &target.path,
                self.limit.saturating_sub(self.before_bytes),
                control,
            )?;
            if known == Some(&current_bytes) {
                let after = if must_be_absent {
                    None
                } else {
                    current.and_then(|tree| tree.originals[id].clone())
                };
                self.before_bytes += current_bytes.len();
                self.changes.insert(
                    target.path.clone(),
                    Change {
                        target,
                        before: Some(current_bytes),
                        after,
                    },
                );
            } else if must_be_absent {
                return Err(disk_changed());
            }
        }
        Ok(())
    }

    pub(crate) fn publish(
        self,
        store: Option<&Path>,
        old: &crate::SessionHead,
        next_head: &crate::SessionHead,
        control: &SessionControl,
        publish_head: impl FnOnce() -> Result<Option<String>, SessionError>,
    ) -> Result<Option<String>, SessionError> {
        self.check_paths()?;
        let mut staged = Vec::new();
        let mut journal = PublishJournal::new(old, next_head);
        let mut parents = BTreeSet::new();
        for change in self
            .changes
            .values()
            .filter(|change| change.before != change.after)
        {
            self.root.metadata(self.root.path())?;
            change.check(&self.files, control)?;
            let (next, backup) = change.stage(control)?;
            parents.insert(change.target.path.parent().expect("module parent"));
            journal.push(
                relative_path(self.files.root_dir(), &change.target.path)?,
                backup.as_ref(),
                change.before.as_deref(),
                change.after.as_deref(),
            );
            staged.push((change, next, BackupGuard::new(backup)));
        }
        let store = store.filter(|_| !staged.is_empty());
        if let Some(store) = store {
            for parent in &parents {
                sync_dir(parent)?;
            }
            // Keep all originals across unwinding and ambiguous directory-sync errors.
            for (_, _, backup) in &mut staged {
                backup.keep();
            }
            if let Err(error) = journal.persist(store, control) {
                if matches!(journal::pending(store), Ok(false)) {
                    for (_, _, backup) in &mut staged {
                        backup.disarm();
                    }
                }
                return Err(error);
            }
        }
        let mut installed = 0;
        let mut result = (|| {
            for (change, next, backup) in &mut staged {
                self.root.metadata(self.root.path())?;
                change.check(&self.files, control)?;
                install(next.take(), &change.target.path, change.before.is_some())?;
                backup.keep();
                installed += 1;
            }
            self.check_paths()?;
            for change in self.changes.values() {
                if change.before == change.after {
                    change.check(&self.files, control)?;
                } else {
                    change.installed_target(&self.files, control)?;
                }
            }
            for parent in parents {
                sync_dir(parent)?;
            }
            control.check()?;
            publish_head()
        })();
        if let Err(error) = &mut result {
            let mut failed = false;
            for (change, _, backup) in staged[..installed].iter_mut().rev() {
                if let Err(restore) = self
                    .root
                    .metadata(self.root.path())
                    .and_then(|_| change.restore(&self.files))
                {
                    failed = true;
                    error.message.push_str(&format!(
                        "; restoring {} failed: {restore}",
                        change.target.id
                    ));
                    if let Some(path) = backup.path() {
                        error
                            .message
                            .push_str(&format!("; backup retained at {}", path.display()));
                    }
                }
            }
            if failed {
                return result;
            }
        } else if matches!(result, Ok(Some(_))) {
            // Do not discard rollback bytes until HEAD is durable.
            return result;
        }
        if let Some(store) = store
            && let Err(cleanup) = journal::finish(store)
        {
            match &mut result {
                Ok(warning) => {
                    *warning = Some(format!("HEAD published, journal cleanup failed: {cleanup}"))
                }
                Err(error) => error
                    .message
                    .push_str(&format!("; journal cleanup failed: {cleanup}")),
            }
            return result;
        }
        for (_, _, backup) in &mut staged {
            backup.disarm();
        }
        result
    }

    fn check_paths(&self) -> Result<(), SessionError> {
        self.root.metadata(self.root.path())?;
        for (id, path) in &self.aliases {
            if Target::resolve(&self.files, id)?.path != self.files.root_dir().join(path) {
                return Err(disk_changed());
            }
        }
        Ok(())
    }
}

fn originals_budget() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "original workspace bytes exceed the recipe budget",
    )
}

impl Change {
    fn check(
        &self,
        files: &FsModuleResolver,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        control.check()?;
        let current = Target::resolve(files, &self.target.id)?;
        let same_target = match (&current.metadata, &self.target.metadata) {
            (None, None) => true,
            (Some(current), Some(before)) => {
                same_identity(current, before) && current.permissions() == before.permissions()
            }
            _ => false,
        };
        if current.path != self.target.path || !same_target {
            return Err(disk_changed());
        }
        if let Some(before) = &self.before
            && (current
                .metadata
                .as_ref()
                .is_none_or(|meta| meta.len() != before.len() as u64)
                || read_bytes(&current.path, before.len(), control)? != *before)
        {
            return Err(disk_changed());
        }
        Ok(())
    }

    fn stage(
        &self,
        control: &SessionControl,
    ) -> Result<(Option<TempFile>, Option<TempFile>), SessionError> {
        let stage = |source: &[u8]| {
            stage_module(
                &self.target.path,
                self.target.metadata.as_ref(),
                source,
                control,
            )
        };
        Ok((
            self.after.as_deref().map(stage).transpose()?,
            self.before.as_deref().map(stage).transpose()?,
        ))
    }

    fn installed_target(
        &self,
        files: &FsModuleResolver,
        control: &SessionControl,
    ) -> Result<Target, SessionError> {
        let path = &self.target.path;
        let id = relative_path(files.root_dir(), path)?;
        let target = Target::canonical(files, &id)?;
        if target.exists() != self.after.is_some() {
            return Err(disk_changed());
        }
        if let Some(after) = &self.after
            && read_bytes(path, after.len(), control)? != *after
        {
            return Err(disk_changed());
        }
        Ok(target)
    }

    fn restore(&self, files: &FsModuleResolver) -> Result<(), SessionError> {
        // Stage a fresh copy so the original backup survives even a failed directory sync.
        let control = SessionControl::default();
        let backup = self
            .before
            .as_deref()
            .map(|bytes| {
                stage_module(
                    &self.target.path,
                    self.target.metadata.as_ref(),
                    bytes,
                    &control,
                )
            })
            .transpose()?;
        let target = self.installed_target(files, &control)?;
        let path = &target.path;
        install(backup, path, target.exists())?;
        sync_dir(path.parent().expect("module parent"))
    }
}

pub(super) fn stage_module(
    path: &Path,
    metadata: Option<&fs::Metadata>,
    source: &[u8],
    control: &SessionControl,
) -> Result<TempFile, SessionError> {
    let parent = path.parent().expect("module parent");
    let (temp, mut file) = match metadata {
        Some(metadata) => {
            let (temp, file) = TempFile::unique(parent, "baozi-module")?;
            file.set_permissions(metadata.permissions())?;
            (temp, file)
        }
        None => TempFile::workspace(parent, "baozi-module")?,
    };
    temp.write(&mut file, source, control)?;
    temp.sync(&file)?;
    Ok(temp)
}

pub(super) fn install(
    next: Option<TempFile>,
    path: &Path,
    exists: bool,
) -> Result<(), SessionError> {
    match (next, exists) {
        (Some(temp), true) => temp.rename(path),
        (Some(temp), false) => temp.link_new(path),
        (None, true) => fs::remove_file(path).map_err(SessionError::from),
        (None, false) => Ok(()),
    }
}

struct BackupGuard {
    file: Option<TempFile>,
    retained: bool,
}

impl BackupGuard {
    fn new(file: Option<TempFile>) -> Self {
        Self {
            file,
            retained: false,
        }
    }
    fn keep(&mut self) {
        self.retained = true;
    }
    fn disarm(&mut self) {
        self.retained = false;
    }
    fn path(&self) -> Option<&Path> {
        self.file.as_ref().map(TempFile::path)
    }
}

impl Drop for BackupGuard {
    fn drop(&mut self) {
        if self.retained
            && let Some(file) = self.file.take()
        {
            file.keep();
        }
    }
}
