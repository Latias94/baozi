use std::fmt::Write as _;
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{SessionControl, SessionError, SessionErrorKind as Kind};

use super::super::paths::{canonical_destination, path_key, same_identity, same_version};
use super::super::{
    MaterializationReport, MaterializationStatus, MaterializedFileOutcome as Outcome,
    MaterializedFileStatus,
};
use super::{Guard, Plan, Target, conflict};

pub(super) fn publish(
    plan: &Plan<'_>,
    commit_seq: u64,
    control: &SessionControl,
) -> MaterializationReport {
    let mut directories = Vec::new();
    let mut outcomes = vec![Outcome::Skipped; plan.targets.len()];
    let error = stage_and_publish(plan, &mut outcomes, control, &mut directories).err();
    if error.is_some() {
        for (path, identity) in directories.into_iter().rev() {
            if plan
                .guard
                .inspect(&path)
                .is_ok_and(|m| m.is_some_and(|m| same_identity(&identity, &m)))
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
                filename: target.name.to_owned(),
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
    directories: &mut Vec<(PathBuf, Metadata)>,
) -> Result<(), SessionError> {
    let mut staged = Vec::new();
    for (index, target) in plan.targets.iter().enumerate() {
        let mut stage = || {
            control.check()?;
            target.recheck(&plan.guard)?;
            if target.matched {
                return Ok(None);
            }
            let parent = target
                .path
                .parent()
                .expect("validated file path has a parent");
            create_parents(&plan.guard, parent, directories)?;
            Staged::new(plan, target, index, control).map(Some)
        };
        if let Some(file) = stage().inspect_err(|error| outcomes[index] = failure_outcome(error))? {
            staged.push(file);
        }
    }
    for (target, outcome) in plan.targets.iter().zip(outcomes.iter_mut()) {
        let confirm = || {
            control.check()?;
            target.recheck(&plan.guard)?;
            if target.matched
                && !matches_bytes(
                    &plan.guard,
                    &target.path,
                    target.before.as_ref().expect("matched file"),
                    target.bytes,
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
        if let Err(mut error) = control.check().and_then(|()| file.install()) {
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
    created: &mut Vec<(PathBuf, Metadata)>,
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
            created.push((path.to_owned(), metadata));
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
    installed: Option<Metadata>,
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
        let staged = TempFile::create(plan, parent, control, |file| {
            for chunk in target.bytes.chunks(64 * 1024) {
                control.check()?;
                file.write_all(chunk)?;
            }
            Ok(())
        })?;
        let backup = match &target.before {
            None => None,
            Some(before) => Some(TempFile::create(plan, parent, control, |destination| {
                let source = open_checked(&plan.guard, &target.path, before)?;
                copy_bounded(&source, destination, before.len(), control)?;
                if !same_version(before, &source.metadata()?) {
                    return Err(conflict(
                        &target.path,
                        "destination changed while backing it up",
                    ));
                }
                destination.set_permissions(before.permissions())?;
                Ok(())
            })?),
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

    fn install(&mut self) -> Result<(), SessionError> {
        self.staged.verify()?;
        self.target.recheck(self.guard)?;
        if self.backup.is_some() {
            self.staged.rename_to(&self.target.path)?;
            self.installed = Some(self.staged.identity.clone());
        } else {
            if let Err(error) = fs::hard_link(&self.staged.path, &self.target.path) {
                if error.kind() == ErrorKind::AlreadyExists {
                    return Err(conflict(
                        &self.target.path,
                        "destination appeared after preflight",
                    ));
                }
                return Err(error.into());
            }
            self.installed = Some(self.staged.identity.clone());
            self.staged.remove()?;
        }
        Ok(())
    }

    fn rollback(&mut self) -> Result<(), SessionError> {
        let Some(installed) = self.installed.take() else {
            return Ok(());
        };
        let path = &self.target.path;
        let verify = || -> Result<(), SessionError> {
            self.guard.inspect(&self.target.requested)?;
            if canonical_destination(&self.target.requested)? != *path
                || !matches_bytes(self.guard, path, &installed, self.target.bytes, || Ok(()))?
            {
                return Err(conflict(path, "destination changed since publication"));
            }
            Ok(())
        };
        if let Err(error) = verify() {
            return Err(conflict(path, &error.message));
        }
        if let Some(backup) = &mut self.backup {
            let result = backup
                .verify()
                .and_then(|()| backup.rename_to(path).map_err(Into::into));
            if let Err(error) = result {
                let saved = std::mem::take(&mut backup.path);
                return Err(conflict(
                    path,
                    &format!("{error}; backup retained at {}", saved.display()),
                ));
            }
        } else {
            fs::remove_file(path)?;
        }
        Ok(())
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
        control: &SessionControl,
        fill: impl FnOnce(&mut File) -> Result<(), SessionError>,
    ) -> Result<Self, SessionError> {
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        let (path, mut file) = loop {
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
            match File::create_new(&path) {
                Ok(file) => break (path, file),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error.into()),
            }
        };
        let mut temp = Self {
            guard: &plan.guard,
            path,
            identity: file.metadata()?,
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

pub(super) fn matches_bytes(
    guard: &Guard,
    path: &Path,
    expected: &Metadata,
    bytes: &[u8],
    check: impl Fn() -> Result<(), SessionError>,
) -> Result<bool, SessionError> {
    if expected.len() != bytes.len() as u64 {
        return Ok(false);
    }
    let mut file = open_checked(guard, path, expected)?;
    let mut buffer = [0; 64 * 1024];
    for chunk in bytes.chunks(buffer.len()) {
        check()?;
        file.read_exact(&mut buffer[..chunk.len()])?;
        if buffer[..chunk.len()] != *chunk {
            return Ok(false);
        }
    }
    if file.read(&mut [0])? != 0
        || !same_version(expected, &file.metadata()?)
        || !guard
            .inspect(path)?
            .is_some_and(|metadata| same_version(expected, &metadata))
    {
        return Err(conflict(path, "destination changed during comparison"));
    }
    Ok(true)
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
