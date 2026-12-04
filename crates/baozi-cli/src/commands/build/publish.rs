//! Preflight and stage the complete build output before publishing any asset.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi::CancellationToken;

use crate::commands::paths::{FileIdentity, FileKey, path_key};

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
        let identity = FileIdentity::read_output(path).map_err(|error| {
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
    for ((path, _), target) in planned.iter().zip(&targets) {
        if target
            .path
            .ancestors()
            .skip(1)
            .any(|parent| output_keys.contains(&FileKey::Path(path_key(parent))))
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
    commit_outputs(&mut staged, cancellation)
}

fn commit_outputs(
    staged: &mut [StagedOutput<'_>],
    cancellation: &CancellationToken,
) -> io::Result<()> {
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
    bytes: &'a [u8],
    temp: Option<tempfile::TempPath>,
    backup: Option<TempPath>,
}

impl<'a> StagedOutput<'a> {
    fn new(target: &'a FileIdentity, bytes: &'a [u8]) -> io::Result<Self> {
        let parent = target
            .path
            .parent()
            .ok_or_else(|| io::Error::other("missing output directory"))?;
        fs::create_dir_all(parent)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".baozi-build-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o666));
        }
        let mut file = builder.tempfile_in(parent)?;
        file.write_all(bytes)?;
        file.flush()?;
        let backup = if target.metadata.is_some() {
            Some(backup_output(parent, &target.path, |path| {
                fs::hard_link(&target.path, path)
            })?)
        } else {
            None
        };
        Ok(Self {
            target: &target.path,
            bytes,
            temp: Some(file.into_temp_path()),
            backup,
        })
    }

    fn commit(&mut self) -> io::Result<()> {
        let temp = self
            .temp
            .take()
            .expect("each staged output is committed once");
        if self.backup.is_some() {
            temp.persist(self.target).map_err(|error| error.error)
        } else {
            match temp.persist_noclobber(self.target) {
                Ok(()) => Ok(()),
                Err(error) if needs_copy_fallback(&error.error) => {
                    create_output(self.target, self.bytes)
                }
                Err(error) => Err(error.error),
            }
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

fn needs_copy_fallback(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Unsupported
            | io::ErrorKind::CrossesDevices
            | io::ErrorKind::PermissionDenied
    )
}

fn create_output(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.flush());
    drop(file);
    if let Err(error) = &result
        && let Err(cleanup) = fs::remove_file(path)
    {
        return Err(io::Error::other(format!(
            "{error}\nremove incomplete output: {cleanup}"
        )));
    }
    result
}

fn backup_output(
    parent: &Path,
    target: &Path,
    link: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<TempPath> {
    match TempPath::create(parent, link) {
        Ok((backup, ())) => Ok(backup),
        Err(error) if needs_copy_fallback(&error) => {
            let (backup, mut saved) = TempPath::create(parent, |path| File::create_new(path))?;
            let mut original = File::open(target)?;
            io::copy(&mut original, &mut saved)?;
            saved.flush()?;
            saved.set_permissions(original.metadata()?.permissions())?;
            Ok(backup)
        }
        Err(error) => Err(error),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_creation_fallback_publishes_a_new_file_and_preserves_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("asset.glb");
        create_output(&target, b"first").unwrap();
        let error = create_output(&target, b"second").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(target).unwrap(), b"first");
    }

    #[test]
    fn a_failed_primary_commit_restores_copied_backups_and_removes_new_sidecars() {
        let dir = tempfile::tempdir().unwrap();
        let planned = [
            (dir.path().join("asset.bin"), b"new buffer".to_vec()),
            (dir.path().join("preview.png"), b"new preview".to_vec()),
            (dir.path().join("asset.gltf"), b"new primary".to_vec()),
        ];
        fs::write(&planned[0].0, b"old buffer").unwrap();
        fs::write(&planned[2].0, b"old primary").unwrap();
        let targets = preflight(&planned, &[], true).unwrap();
        let mut staged = planned
            .iter()
            .zip(&targets)
            .map(|((_, bytes), target)| StagedOutput::new(target, bytes).unwrap())
            .collect::<Vec<_>>();
        staged[0].backup = Some(
            backup_output(dir.path(), staged[0].target, |_| {
                Err(io::ErrorKind::Unsupported.into())
            })
            .unwrap(),
        );
        fs::remove_file(staged[2].temp.as_deref().unwrap()).unwrap();

        let error = commit_outputs(&mut staged, &CancellationToken::new()).unwrap_err();
        assert!(error.to_string().contains("asset.gltf"), "{error}");
        assert_eq!(fs::read(&planned[0].0).unwrap(), b"old buffer");
        assert!(!planned[1].0.exists());
        assert_eq!(fs::read(&planned[2].0).unwrap(), b"old primary");
        drop(staged);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_symlink_inserted_after_preflight() {
        let dir = tempfile::tempdir().unwrap();
        let unrelated = dir.path().join("unrelated");
        fs::write(&unrelated, b"untouched").unwrap();
        let planned = [(dir.path().join("asset.glb"), b"new".to_vec())];
        let targets = preflight(&planned, &[], true).unwrap();
        std::os::unix::fs::symlink(&unrelated, &planned[0].0).unwrap();

        let error = publish(&planned, &[], &targets, true, &CancellationToken::new()).unwrap_err();
        assert!(error.to_string().contains("symlink"), "{error}");
        assert_eq!(fs::read_link(&planned[0].0).unwrap(), unrelated);
        assert_eq!(fs::read(unrelated).unwrap(), b"untouched");
    }
}
