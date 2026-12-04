//! Preflight and stage the complete build output before publishing any asset.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi::CancellationToken;

use crate::commands::paths::{FileIdentity, path_key};

pub(super) fn preflight(
    planned: &[(PathBuf, Vec<u8>)],
    inputs: &[PathBuf],
    overwrite: bool,
) -> io::Result<Vec<FileIdentity>> {
    let mut input_keys = HashSet::new();
    for input in inputs {
        input_keys.extend(FileIdentity::read(input)?.keys());
    }
    let mut output_keys = HashSet::new();
    let mut targets = Vec::with_capacity(planned.len());
    for (path, _) in planned {
        let identity = FileIdentity::read(path).map_err(|error| {
            io::Error::other(format!("resolve output {}: {error}", path.display()))
        })?;
        if identity.keys().any(|key| input_keys.contains(&key)) {
            return Err(io::Error::other(format!(
                "refusing to overwrite input with output {}",
                path.display()
            )));
        }
        if identity.keys().any(|key| !output_keys.insert(key)) {
            return Err(io::Error::other(format!(
                "output paths collide at {}",
                path.display()
            )));
        }
        targets.push(identity);
    }
    let destinations: HashSet<_> = targets.iter().map(|file| path_key(&file.path)).collect();
    for ((path, _), target) in planned.iter().zip(&targets) {
        if target
            .path
            .ancestors()
            .skip(1)
            .any(|parent| destinations.contains(&path_key(parent)))
        {
            return Err(io::Error::other(format!(
                "output paths collide at {}",
                path.display()
            )));
        }
        match &target.metadata {
            Some(metadata) if !metadata.is_file() => {
                return Err(io::Error::other(format!(
                    "output is not a regular file: {}",
                    path.display()
                )));
            }
            Some(_) if !overwrite => {
                return Err(io::Error::other(format!(
                    "output exists: {} (use --overwrite to replace it)",
                    path.display()
                )));
            }
            None if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink()) => {
                return Err(io::Error::other(format!(
                    "output is a dangling symlink: {}",
                    path.display()
                )));
            }
            _ => {}
        }
    }
    Ok(targets)
}

pub(super) fn publish(
    planned: &[(PathBuf, Vec<u8>)],
    inputs: &[PathBuf],
    targets: &[FileIdentity],
    overwrite: bool,
    cancellation: &CancellationToken,
) -> io::Result<()> {
    let mut staged = Vec::with_capacity(targets.len());
    for ((_, bytes), target) in planned.iter().zip(targets) {
        check_cancelled(cancellation)?;
        staged.push(StagedOutput::new(target, bytes).map_err(|error| {
            io::Error::other(format!("stage {}: {error}", target.path.display()))
        })?);
    }
    let current = preflight(planned, inputs, overwrite)?;
    for (before, after) in targets.iter().zip(current) {
        if before.metadata.is_some() != after.metadata.is_some() || !before.keys().eq(after.keys())
        {
            return Err(io::Error::other(format!(
                "output changed during staging: {}",
                before.path.display()
            )));
        }
    }
    for index in 0..staged.len() {
        let result = check_cancelled(cancellation).and_then(|()| staged[index].commit());
        if let Err(error) = result {
            let mut message = format!("publish {}: {error}", staged[index].target.display());
            for previous in staged[..index].iter_mut().rev() {
                if let Err(error) = previous.rollback() {
                    use std::fmt::Write as _;
                    let _ = write!(message, "\nrestore {}: {error}", previous.target.display());
                }
            }
            return Err(io::Error::other(message));
        }
    }
    Ok(())
}

struct StagedOutput<'a> {
    target: &'a Path,
    temp: TempPath,
    backup: Option<TempPath>,
}

impl<'a> StagedOutput<'a> {
    fn new(target: &'a FileIdentity, bytes: &[u8]) -> io::Result<Self> {
        let parent = target
            .path
            .parent()
            .ok_or_else(|| io::Error::other("missing output directory"))?;
        fs::create_dir_all(parent)?;
        let (temp, mut file) = TempPath::create(parent, |path| {
            OpenOptions::new().write(true).create_new(true).open(path)
        })?;
        file.write_all(bytes)?;
        file.flush()?;
        drop(file);
        let backup = if target.metadata.is_some() {
            let (backup, ()) = TempPath::create(parent, |path| fs::hard_link(&target.path, path))?;
            Some(backup)
        } else {
            None
        };
        Ok(Self {
            target: &target.path,
            temp,
            backup,
        })
    }

    fn commit(&mut self) -> io::Result<()> {
        if self.backup.is_some() {
            self.temp.rename_to(self.target)
        } else {
            // A hard link publishes the staged inode atomically and fails if a
            // destination appeared after preflight.
            fs::hard_link(&self.temp.0, self.target)
        }
    }

    fn rollback(&mut self) -> io::Result<()> {
        let Some(mut backup) = self.backup.take() else {
            return fs::remove_file(self.target);
        };
        if let Err(error) = backup.rename_to(self.target) {
            let recovery = std::mem::take(&mut backup.0);
            return Err(io::Error::other(format!(
                "{error} (backup retained at {})",
                recovery.display()
            )));
        }
        Ok(())
    }
}

struct TempPath(PathBuf);

impl TempPath {
    fn create<T>(dir: &Path, create: impl Fn(&Path) -> io::Result<T>) -> io::Result<(Self, T)> {
        static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);
        let pid = std::process::id();
        loop {
            let seq = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!(".baozi-build-{pid}-{seq}.tmp"));
            match create(&path) {
                Ok(value) => return Ok((Self(path), value)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn rename_to(&mut self, target: &Path) -> io::Result<()> {
        fs::rename(&self.0, target)?;
        self.0.clear();
        Ok(())
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}

fn check_cancelled(cancellation: &CancellationToken) -> io::Result<()> {
    if cancellation.is_cancelled() {
        Err(io::Error::other("build cancelled"))
    } else {
        Ok(())
    }
}
