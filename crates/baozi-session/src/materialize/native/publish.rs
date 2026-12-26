use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::{SessionControl, SessionError, SessionErrorKind as Kind};

use super::super::paths::{DirectoryIdentity, path_key, same_version};
use super::super::{
    MaterializationReport, MaterializationStatus, MaterializedFileOutcome as Outcome,
    MaterializedFileStatus,
};
use super::{Guard, Payload, Plan, Target, conflict, locks::lock_directory};

#[cfg(test)]
fn publish(plan: &Plan<'_>, commit_seq: u64, control: &SessionControl) -> MaterializationReport {
    publish_checked(plan, commit_seq, control, || Ok(()))
}

pub(super) fn publish_checked(
    plan: &Plan<'_>,
    commit_seq: u64,
    control: &SessionControl,
    confirm_head: impl FnOnce() -> Result<(), SessionError>,
) -> MaterializationReport {
    let mut directories = Vec::new();
    let mut outcomes = vec![Outcome::Skipped; plan.targets.len()];
    let error =
        stage_and_publish(plan, &mut outcomes, control, &mut directories, confirm_head).err();
    if error.is_some() {
        for (path, identity) in directories.into_iter().rev() {
            if plan
                .guard
                .inspect(&path)
                .is_ok_and(|m| m.is_some_and(|m| identity.matches(&path, &m).unwrap_or(false)))
            {
                let _ = fs::remove_dir(path);
            }
        }
    }
    MaterializationReport {
        commit_seq,
        status: if error.is_some() {
            MaterializationStatus::Failed
        } else {
            MaterializationStatus::Complete
        },
        files: plan
            .targets
            .iter()
            .zip(outcomes)
            .map(|(target, status)| MaterializedFileStatus {
                filename: target.name.clone(),
                status,
            })
            .collect(),
        error,
    }
}

fn stage_and_publish(
    plan: &Plan<'_>,
    outcomes: &mut [Outcome],
    control: &SessionControl,
    directories: &mut Vec<(PathBuf, DirectoryIdentity)>,
    confirm_head: impl FnOnce() -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    // Preflight the original target versions before creating any directories. Then lock
    // each parent in path order so another store cannot install during rollback.
    let mut parents = BTreeMap::new();
    for (target, outcome) in plan.targets.iter().zip(outcomes.iter_mut()) {
        control.check()?;
        target
            .recheck(&plan.guard)
            .inspect_err(|error| *outcome = failure_outcome(error))?;
        let parent = target
            .path
            .parent()
            .expect("validated file path has a parent");
        parents.insert(path_key(parent), parent);
    }
    let mut locks = Vec::with_capacity(parents.len());
    for parent in parents.into_values() {
        control.check()?;
        create_parents(&plan.guard, parent, directories)?;
        locks.push(lock_directory(&plan.guard, parent, control)?);
    }
    if let Err(error) = confirm_head() {
        for (target, outcome) in plan.targets.iter().zip(outcomes.iter_mut()) {
            if !target.matched {
                *outcome = failure_outcome(&error);
            }
        }
        return Err(error);
    }
    let mut staged = Vec::new();
    for (index, target) in plan.targets.iter().enumerate() {
        let stage = || {
            control.check()?;
            target.recheck(&plan.guard)?;
            if target.matched {
                return Ok(None);
            }
            Staged::new(plan, target, index, control).map(Some)
        };
        if let Some(file) = stage().inspect_err(|error| outcomes[index] = failure_outcome(error))? {
            staged.push(file);
        }
    }
    for (target, outcome) in plan.targets.iter().zip(outcomes.iter_mut()) {
        if plan.targets.len() == 1 && !target.matched {
            // Installation rechecks this target immediately before publication.
            break;
        }
        let confirm = || {
            control.check()?;
            target.recheck(&plan.guard)?;
            if target.matched
                && !matches_payload(
                    &plan.guard,
                    &target.path,
                    target.before.as_ref().expect("matched file"),
                    &target.payload,
                    || control.check(),
                )?
            {
                return Err(conflict(
                    &target.path,
                    "matching file changed after preflight",
                ));
            }
            Ok(())
        };
        confirm().inspect_err(|error| *outcome = failure_outcome(error))?;
        if target.matched {
            if matches!(target.payload, Payload::Retained(..)) {
                target
                    .payload
                    .copy_to(&mut io::sink(), control)
                    .inspect_err(|error| *outcome = failure_outcome(error))?;
            }
            *outcome = Outcome::AlreadyMatched;
        }
    }
    publish_staged(&mut staged, outcomes, control)
}

fn publish_staged(
    staged: &mut [Staged<'_>],
    outcomes: &mut [Outcome],
    control: &SessionControl,
) -> Result<(), SessionError> {
    for index in 0..staged.len() {
        let file = &mut staged[index];
        let outcome = &mut outcomes[file.index];
        if let Err(mut error) = control.check().and_then(|()| file.install(control)) {
            *outcome = failure_outcome(&error);
            for file in staged[..=index].iter_mut().rev() {
                if file.installed.is_none() {
                    continue;
                }
                let outcome = &mut outcomes[file.index];
                if let Err(rollback) = file.rollback() {
                    *outcome = Outcome::Conflict;
                    error.kind = Kind::MaterializationConflict;
                    let _ = write!(error.message, "\nrollback: {}", rollback.message);
                } else if *outcome == Outcome::Written {
                    *outcome = Outcome::Failed;
                }
            }
            return Err(error);
        }
        *outcome = Outcome::Written;
    }
    Ok(())
}

fn failure_outcome(error: &SessionError) -> Outcome {
    match error.kind {
        Kind::MaterializationConflict | Kind::PathExcluded => Outcome::Conflict,
        _ => Outcome::Failed,
    }
}

fn create_parents(
    guard: &Guard,
    parent: &Path,
    created: &mut Vec<(PathBuf, DirectoryIdentity)>,
) -> Result<(), SessionError> {
    let mut missing = Vec::new();
    for path in parent.ancestors() {
        if let Some(metadata) = guard.inspect(path)? {
            if !metadata.is_dir() {
                return Err(conflict(path, "output ancestor is not a directory"));
            }
            break;
        }
        missing.push(path);
    }
    for path in missing.into_iter().rev() {
        guard.inspect(path)?;
        let made = match fs::create_dir(path) {
            Ok(()) => true,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => false,
            Err(error) => return Err(error.into()),
        };
        let metadata = guard
            .inspect(path)?
            .filter(Metadata::is_dir)
            .ok_or_else(|| conflict(path, "output directory changed while creating it"))?;
        if made {
            created.push((
                path.to_owned(),
                DirectoryIdentity::capture(path, &metadata)?,
            ));
        }
    }
    Ok(())
}

struct Staged<'a> {
    guard: &'a Guard,
    target: &'a Target<'a>,
    index: usize,
    staged: TempFile<'a>,
    backup: Option<TempFile<'a>>,
    installed: Option<(Metadata, bool)>,
}

impl<'a> Staged<'a> {
    fn new(
        plan: &'a Plan<'_>,
        target: &'a Target<'_>,
        index: usize,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        let parent = target
            .path
            .parent()
            .expect("validated file path has a parent");
        let mode = if target.before.is_some() {
            0o600
        } else {
            0o666
        };
        let staged = TempFile::create(plan, parent, mode, control, |file| {
            target.payload.copy_to(file, control)?;
            if let Some(before) = &target.before {
                file.set_permissions(before.permissions())?;
            }
            Ok(())
        })?;
        let backup = match &target.before {
            None => None,
            Some(before) => Some(TempFile::create(
                plan,
                parent,
                0o600,
                control,
                |destination| {
                    let source = open_checked(&plan.guard, &target.path, before)?;
                    copy_bounded(&source, destination, before.len(), control)?;
                    if !same_version(before, &source.metadata()?) {
                        return Err(conflict(
                            &target.path,
                            "destination changed while backing it up",
                        ));
                    }
                    Ok(())
                },
            )?),
        };
        Ok(Self {
            guard: &plan.guard,
            target,
            index,
            staged,
            backup,
            installed: None,
        })
    }

    fn install(&mut self, control: &SessionControl) -> Result<(), SessionError> {
        self.staged.verify()?;
        self.target.recheck(self.guard)?;
        if self.backup.is_some() {
            self.staged.rename_to(&self.target.path)?;
            self.installed = Some((self.staged.identity.clone(), true));
            return Ok(());
        }
        match fs::hard_link(&self.staged.path, &self.target.path) {
            Ok(()) => {
                self.installed = Some((self.staged.identity.clone(), true));
                self.staged.remove()?;
                Ok(())
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(conflict(
                &self.target.path,
                "destination appeared after preflight",
            )),
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::Unsupported | ErrorKind::PermissionDenied
                ) =>
            {
                self.install_copy(control)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn install_copy(&mut self, control: &SessionControl) -> Result<(), SessionError> {
        // Exclusive creation makes it possible to remove an interrupted copy without
        // treating bytes owned by another writer as ours.
        let mut destination = create_file(&self.target.path, 0o666).map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                conflict(&self.target.path, "destination appeared after preflight")
            } else {
                error.into()
            }
        })?;
        let source = File::open(&self.staged.path);
        let result = (|| {
            copy_bounded(
                &source?,
                &mut destination,
                self.staged.identity.len(),
                control,
            )?;
            Ok::<_, SessionError>(destination.sync_all()?)
        })();
        self.installed = Some((destination.metadata()?, result.is_ok()));
        result
    }

    fn rollback(&mut self) -> Result<(), SessionError> {
        let Some((installed, complete)) = self.installed.take() else {
            return Ok(());
        };
        let path = &self.target.path;
        let result =
            (|| {
                let current = self.target.inspect_current(self.guard)?;
                let matches =
                    if complete {
                        matches_payload(self.guard, path, &installed, &self.target.payload, || {
                            Ok(())
                        })?
                    } else {
                        current.is_some_and(|now| same_version(&installed, &now))
                    };
                if !matches {
                    return Err(conflict(path, "destination changed since publication"));
                }
                if let Some(backup) = &mut self.backup {
                    backup.verify()?;
                    fs::set_permissions(
                        &backup.path,
                        self.target
                            .before
                            .as_ref()
                            .expect("overwrite backup")
                            .permissions(),
                    )?;
                    backup.rename_to(path)?;
                } else {
                    fs::remove_file(path)?;
                }
                Ok(())
            })();
        result.map_err(|error: SessionError| {
            let mut message = error.message;
            if let Some(backup) = &mut self.backup {
                let saved = std::mem::take(&mut backup.path);
                let _ = write!(message, "; backup retained at {}", saved.display());
            }
            conflict(path, &message)
        })
    }
}

struct TempFile<'a> {
    guard: &'a Guard,
    path: PathBuf,
    identity: Metadata,
}

impl<'a> TempFile<'a> {
    fn create(
        plan: &'a Plan<'_>,
        parent: &Path,
        mode: u32,
        control: &SessionControl,
        fill: impl FnOnce(&mut File) -> Result<(), SessionError>,
    ) -> Result<Self, SessionError> {
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        // Hold freshly created temp files that inherit a deleted protected input's recycled
        // inode open long enough for the OS to allocate an uncollided inode, then clean up.
        struct RecycledProbes(Vec<(PathBuf, File)>);
        impl Drop for RecycledProbes {
            fn drop(&mut self) {
                for (path, file) in self.0.drain(..) {
                    drop(file);
                    let _ = fs::remove_file(path);
                }
            }
        }
        let max_probes = plan.guard.inputs.len().min(64);
        let mut recycled = RecycledProbes(Vec::new());
        let (path, mut file, identity) = loop {
            control.check()?;
            let seq = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(
                ".baozi-materialize-{}-{seq}.tmp",
                std::process::id()
            ));
            let key = path_key(&path);
            if plan
                .names
                .range(key.clone()..)
                .next()
                .is_some_and(|target| target.starts_with(&key))
            {
                continue;
            }
            if plan.guard.inspect(&path)?.is_some() {
                continue;
            }
            match create_file(&path, mode) {
                Ok(file) => {
                    let identity = match file.metadata() {
                        Ok(identity) => identity,
                        Err(error) => {
                            drop(file);
                            let _ = fs::remove_file(&path);
                            return Err(error.into());
                        }
                    };
                    if plan.guard.aliases_protected_input(&identity)
                        && recycled.0.len() < max_probes
                    {
                        recycled.0.push((path, file));
                        continue;
                    }
                    break (path, file, identity);
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error.into()),
            }
        };
        drop(recycled);
        let mut temp = Self {
            guard: &plan.guard,
            path,
            identity,
        };
        temp.verify()?;
        let result = fill(&mut file).and_then(|()| Ok(file.sync_all()?));
        temp.identity = file.metadata()?;
        result?;
        drop(file);
        temp.verify()?;
        Ok(temp)
    }

    fn verify(&self) -> Result<(), SessionError> {
        if !self
            .guard
            .inspect(&self.path)?
            .is_some_and(|now| same_version(&self.identity, &now))
        {
            return Err(conflict(&self.path, "staged file changed"));
        }
        Ok(())
    }

    fn rename_to(&mut self, target: &Path) -> io::Result<()> {
        fs::rename(&self.path, target)?;
        self.path.clear();
        Ok(())
    }

    fn remove(&mut self) -> Result<(), SessionError> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        match self.guard.root.metadata(&self.path)? {
            Some(now) if same_version(&self.identity, &now) => fs::remove_file(&self.path)?,
            None => (),
            Some(_) => return Err(conflict(&self.path, "staged file changed during cleanup")),
        }
        self.path.clear();
        Ok(())
    }
}

impl Drop for TempFile<'_> {
    fn drop(&mut self) {
        let _ = self.remove();
    }
}

fn open_checked(guard: &Guard, path: &Path, expected: &Metadata) -> Result<File, SessionError> {
    if !guard
        .inspect(path)?
        .is_some_and(|metadata| same_version(expected, &metadata))
    {
        return Err(conflict(path, "destination changed before opening"));
    }
    let file = File::open(path)?;
    if !same_version(expected, &file.metadata()?)
        || !guard
            .inspect(path)?
            .is_some_and(|metadata| same_version(expected, &metadata))
    {
        return Err(conflict(path, "destination changed while opening"));
    }
    Ok(file)
}

fn create_file(path: &Path, mode: u32) -> io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    options.write(true).create_new(true).open(path)
}

pub(super) fn matches_payload(
    guard: &Guard,
    path: &Path,
    expected: &Metadata,
    payload: &Payload<'_>,
    check: impl Fn() -> Result<(), SessionError>,
) -> Result<bool, SessionError> {
    if expected.len() != payload.len() {
        return Ok(false);
    }
    let mut file = open_checked(guard, path, expected)?;
    let mut buffer = [0; 64 * 1024];
    let matches = match payload {
        Payload::Generated(bytes) => {
            for chunk in bytes.chunks(buffer.len()) {
                check()?;
                file.read_exact(&mut buffer[..chunk.len()])?;
                if buffer[..chunk.len()] != *chunk {
                    return Ok(false);
                }
            }
            true
        }
        Payload::Retained(_, artifact) => {
            let mut hash = Sha256::new();
            let mut remaining = expected.len();
            while remaining > 0 {
                check()?;
                let size = remaining.min(buffer.len() as u64) as usize;
                file.read_exact(&mut buffer[..size])?;
                hash.update(&buffer[..size]);
                remaining -= size as u64;
            }
            crate::store::hex(&hash.finalize()) == artifact.sha256
        }
    };
    if file.read(&mut [0])? != 0
        || !same_version(expected, &file.metadata()?)
        || !guard
            .inspect(path)?
            .is_some_and(|metadata| same_version(expected, &metadata))
    {
        return Err(conflict(path, "destination changed during comparison"));
    }
    Ok(matches)
}

fn copy_bounded(
    source: &File,
    destination: &mut File,
    size: u64,
    control: &SessionControl,
) -> Result<(), SessionError> {
    let mut bounded = source.take(size);
    let mut buffer = [0; 64 * 1024];
    while bounded.limit() > 0 {
        control.check()?;
        let count = bounded.read(&mut buffer)?;
        if count == 0 {
            return Err(io::Error::from(ErrorKind::UnexpectedEof).into());
        }
        destination.write_all(&buffer[..count])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
