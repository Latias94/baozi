use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use baozi::{CancellationToken, ImportReport};
use tempfile::NamedTempFile;

use crate::commands::paths::{FileIdentity, FileKey, path_key};

pub(super) struct Destination<'a> {
    requested: &'a Path,
    inputs: Vec<PathBuf>,
    initial_input_keys: HashSet<FileKey>,
    target: FileIdentity,
    overwrite: bool,
}

impl<'a> Destination<'a> {
    pub(super) fn new(
        requested: &'a Path,
        sources: [(&Path, &ImportReport); 2],
        overwrite: bool,
    ) -> io::Result<Self> {
        let mut inputs = Vec::new();
        for (path, report) in sources {
            // `read_file` roots asset paths at the parent of the supplied filename.
            let root = path.parent().unwrap_or_else(|| Path::new("."));
            inputs.push(path.to_owned());
            inputs.extend(
                report
                    .observed_assets
                    .iter()
                    .map(|asset| root.join(asset.path.as_str())),
            );
        }
        let mut initial_input_keys = HashSet::new();
        for input in &inputs {
            initial_input_keys.extend(FileIdentity::read(input)?.keys());
        }
        let target = validate(requested, &inputs, &initial_input_keys, overwrite)?;
        Ok(Self {
            requested,
            inputs,
            initial_input_keys,
            target,
            overwrite,
        })
    }

    pub(super) fn publish(
        self,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> io::Result<PathBuf> {
        check_cancelled(cancellation)?;
        let target = self.revalidate()?;
        let parent = target
            .path
            .parent()
            .ok_or_else(|| io::Error::other("missing heatmap directory"))?;
        fs::create_dir_all(parent)?;
        let mut file = tempfile::Builder::new()
            .prefix(".baozi-diff-")
            .tempfile_in(parent)?;
        for chunk in bytes.chunks(64 * 1024) {
            check_cancelled(cancellation)?;
            file.write_all(chunk)?;
        }
        file.flush()?;
        let target = self.revalidate()?;
        check_cancelled(cancellation)?;
        persist(file, &target)?;
        Ok(self.requested.to_owned())
    }

    fn revalidate(&self) -> io::Result<FileIdentity> {
        let target = validate(
            self.requested,
            &self.inputs,
            &self.initial_input_keys,
            self.overwrite,
        )?;
        if self.target.metadata.is_some() != target.metadata.is_some()
            || !self.target.keys().eq(target.keys())
        {
            return Err(io::Error::other(format!(
                "heatmap destination changed during staging: {}",
                self.requested.display()
            )));
        }
        Ok(target)
    }
}

fn validate(
    path: &Path,
    inputs: &[PathBuf],
    initial_input_keys: &HashSet<FileKey>,
    overwrite: bool,
) -> io::Result<FileIdentity> {
    let target = FileIdentity::read_output(path)?;
    let ancestors: HashSet<_> = target
        .path
        .ancestors()
        .skip(1)
        .map(|parent| FileKey::Path(path_key(parent)))
        .collect();
    let collision = || {
        io::Error::other(format!(
            "refusing to overwrite input with heatmap {}",
            path.display()
        ))
    };
    if target.keys().any(|key| initial_input_keys.contains(&key))
        || ancestors.iter().any(|key| initial_input_keys.contains(key))
    {
        return Err(collision());
    }
    match &target.metadata {
        Some(metadata) if !metadata.is_file() => {
            return Err(io::Error::other(format!(
                "heatmap destination is not a regular file: {}",
                path.display()
            )));
        }
        Some(_) if !overwrite => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "heatmap destination exists: {} (use --overwrite to replace it)",
                    path.display()
                ),
            ));
        }
        _ => {}
    }
    for input in inputs {
        let identity = FileIdentity::read(input)?;
        if target.aliases(&identity) || identity.keys().any(|key| ancestors.contains(&key)) {
            return Err(collision());
        }
        #[cfg(windows)]
        if windows_hardlink_alias(&target, &identity)? {
            return Err(collision());
        }
    }
    Ok(target)
}

#[cfg(windows)]
fn windows_hardlink_alias(target: &FileIdentity, input: &FileIdentity) -> io::Result<bool> {
    use std::os::windows::fs::MetadataExt as _;

    let Some((dest, source)) = target.metadata.as_ref().zip(input.metadata.as_ref()) else {
        return Ok(false);
    };
    if !source.is_file()
        || dest.file_size() != source.file_size()
        || dest.creation_time() != source.creation_time()
        || dest.last_write_time() != source.last_write_time()
    {
        return Ok(false);
    }
    // Stable Windows metadata does not expose file IDs. A shared lock on the target
    // conflicts with a nonblocking exclusive lock through another handle to the same file.
    let dest = fs::File::open(&target.path)?;
    let source = fs::File::open(&input.path)?;
    dest.try_lock_shared()?;
    match source.try_lock() {
        Ok(()) => Ok(false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

fn persist(file: NamedTempFile, target: &FileIdentity) -> io::Result<()> {
    let path_stage = file.into_temp_path();
    let result = if target.metadata.is_some() {
        path_stage.persist(&target.path)
    } else {
        path_stage.persist_noclobber(&target.path)
    };
    result.map_err(|error| error.error)
}

fn check_cancelled(cancellation: &CancellationToken) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "heatmap publication cancelled",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_created_after_revalidation_is_not_replaced_even_with_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("heatmap.png");
        let mut file = NamedTempFile::new_in(dir.path()).unwrap();
        file.write_all(b"staged").unwrap();
        let staged = file.path().to_owned();
        let target = validate(&dest, &[], &HashSet::new(), true).unwrap();
        fs::write(&dest, b"late writer").unwrap();
        let error = persist(file, &target).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(dest).unwrap(), b"late writer");
        assert!(!staged.exists());
    }
}
