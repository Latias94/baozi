use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{SessionError, SessionErrorKind};

pub(super) fn io_error(path: &Path, error: io::Error) -> SessionError {
    SessionError::new(SessionErrorKind::Io, format!("{}: {error}", path.display()))
}

fn missing(path: &Path) -> SessionError {
    SessionError::new(
        SessionErrorKind::StoreCorrupted,
        format!("missing session path {}", path.display()),
    )
}

pub(super) fn invalid_path(path: &Path, expected: &str) -> SessionError {
    SessionError::new(
        SessionErrorKind::StoreCorrupted,
        format!("expected {expected} at {}", path.display()),
    )
}

pub(super) fn metadata(path: &Path) -> Result<Option<Metadata>, SessionError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(path, error)),
    }
}

fn is_redirect(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        // Refuse junctions and other reparse points as well as ordinary symlinks.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

pub(super) fn checked_root(path: &Path, allow_missing_leaf: bool) -> Result<PathBuf, SessionError> {
    if path.as_os_str().is_empty() {
        return Err(SessionError::new(
            SessionErrorKind::InvalidRequest,
            "session directory is empty",
        ));
    }
    let absolute = std::path::absolute(path).map_err(|error| io_error(path, error))?;
    let mut root = PathBuf::new();
    let mut components = absolute.components().peekable();
    while let Some(component) = components.next() {
        match component {
            Component::Prefix(_) | Component::RootDir => root.push(component),
            Component::CurDir => {}
            Component::ParentDir => {
                root.pop();
            }
            Component::Normal(name) => {
                root.push(name);
                match metadata(&root)? {
                    Some(meta) if is_redirect(&meta) => {
                        return Err(SessionError::new(
                            SessionErrorKind::PathExcluded,
                            format!("symlink in session path {}", root.display()),
                        ));
                    }
                    Some(meta) if meta.is_dir() => {}
                    Some(_) => return Err(invalid_path(&root, "a directory")),
                    None if allow_missing_leaf && components.peek().is_none() => {}
                    None => return Err(missing(&root)),
                }
            }
        }
    }
    Ok(root)
}

pub(super) fn require_dir(path: &Path) -> Result<(), SessionError> {
    let meta = metadata(path)?.ok_or_else(|| missing(path))?;
    if is_redirect(&meta) || !meta.is_dir() {
        return Err(invalid_path(path, "a regular directory"));
    }
    Ok(())
}

pub(super) fn require_file(path: &Path) -> Result<(), SessionError> {
    let meta = metadata(path)?.ok_or_else(|| missing(path))?;
    if is_redirect(&meta) || !meta.is_file() {
        return Err(invalid_path(path, "a regular file"));
    }
    Ok(())
}

pub(super) fn open_file(path: &Path, writable: bool) -> Result<File, SessionError> {
    require_file(path)?;
    let opened = if writable {
        OpenOptions::new().read(true).write(true).open(path)
    } else {
        File::open(path)
    };
    opened.map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            missing(path)
        } else {
            io_error(path, error)
        }
    })
}

pub(super) fn read_file(path: &Path) -> Result<Vec<u8>, SessionError> {
    let mut bytes = Vec::new();
    open_file(path, false)?
        .read_to_end(&mut bytes)
        .map_err(|error| io_error(path, error))?;
    Ok(bytes)
}

pub(super) fn sync_dir(path: &Path) -> Result<(), SessionError> {
    #[cfg(unix)]
    {
        require_dir(path)?;
        File::open(path)
            .and_then(|file| file.sync_all())
            .map_err(|error| io_error(path, error))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(super) fn next_sequence() -> u64 {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
}

pub(super) struct TempFile {
    pub(super) path: PathBuf,
    pending: bool,
}

impl TempFile {
    pub(super) fn create(path: PathBuf) -> Result<(Self, File), SessionError> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| io_error(&path, error))?;
        Ok((
            Self {
                path,
                pending: true,
            },
            file,
        ))
    }

    pub(super) fn unique(directory: &Path, stem: &str) -> Result<(Self, File), SessionError> {
        loop {
            let path = directory.join(format!(
                ".{stem}.{}.{}.tmp",
                std::process::id(),
                next_sequence()
            ));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    return Ok((
                        Self {
                            path,
                            pending: true,
                        },
                        file,
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => require_file(&path)?,
                Err(error) => return Err(io_error(&path, error)),
            }
        }
    }

    pub(super) fn write(&self, file: &mut File, bytes: &[u8]) -> Result<(), SessionError> {
        file.write_all(bytes)
            .map_err(|error| io_error(&self.path, error))
    }

    pub(super) fn sync(&self, file: &File) -> Result<(), SessionError> {
        file.sync_all().map_err(|error| io_error(&self.path, error))
    }

    pub(super) fn rename(mut self, destination: &Path) -> Result<(), SessionError> {
        fs::rename(&self.path, destination).map_err(|error| io_error(destination, error))?;
        self.pending = false;
        Ok(())
    }

    pub(super) fn remove(mut self) -> Result<(), SessionError> {
        fs::remove_file(&self.path).map_err(|error| io_error(&self.path, error))?;
        self.pending = false;
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.pending {
            let _ = fs::remove_file(&self.path);
        }
    }
}
