use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{SessionControl, SessionError, SessionErrorKind};

use crate::store::{IO_BLOCK_BYTES, ReadLength};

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

pub(crate) fn checked_root(path: &Path, allow_missing_leaf: bool) -> Result<PathBuf, SessionError> {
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

pub(super) fn file_length(file: &File, path: &Path) -> Result<u64, SessionError> {
    Ok(file
        .metadata()
        .map_err(|error| io_error(path, error))?
        .len())
}

pub(super) fn read_buffer(byte_len: u64) -> Result<Vec<u8>, SessionError> {
    let reserve_error = || {
        SessionError::new(
            SessionErrorKind::BudgetExceeded,
            "session object cannot fit in memory",
        )
    };
    let size = usize::try_from(byte_len).map_err(|_| reserve_error())?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| reserve_error())?;
    Ok(bytes)
}

pub(super) fn read_file(
    path: &Path,
    length: ReadLength,
    control: &SessionControl,
) -> Result<Vec<u8>, SessionError> {
    control.check()?;
    let mut file = open_file(path, false)?;
    let byte_len = file_length(&file, path)?;
    if !length.accepts(byte_len) {
        return Err(invalid_path(path, "a session record of bounded length"));
    }
    let mut bytes = read_buffer(byte_len)?;
    read_stream(path, &mut file, byte_len, control, |_, block| {
        bytes.extend_from_slice(block);
        Ok(())
    })?;
    Ok(bytes)
}

pub(super) fn read_stream(
    path: &Path,
    file: &mut File,
    byte_len: u64,
    control: &SessionControl,
    mut on_block: impl FnMut(u64, &[u8]) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    let mut buffer = [0; IO_BLOCK_BYTES];
    let mut position = 0;
    while position < byte_len {
        control.check()?;
        let size = (byte_len - position).min(buffer.len() as u64) as usize;
        let block = &mut buffer[..size];
        file.read_exact(block).map_err(|error| {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                invalid_path(path, "a file with its declared length")
            } else {
                io_error(path, error)
            }
        })?;
        on_block(position, block)?;
        position += size as u64;
    }
    control.check()?;
    if file
        .read(&mut buffer[..1])
        .map_err(|error| io_error(path, error))?
        != 0
    {
        return Err(invalid_path(path, "a file with its declared length"));
    }
    Ok(())
}

pub(crate) fn sync_dir(path: &Path) -> Result<(), SessionError> {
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

pub(super) fn remove_file(path: &Path) -> Result<(), SessionError> {
    require_file(path)?;
    fs::remove_file(path).map_err(|error| io_error(path, error))
}

pub(super) fn temp_name(name: &OsStr, stem: &str) -> bool {
    let Some(name) = name.to_str().and_then(|name| name.strip_prefix('.')) else {
        return false;
    };
    name.strip_prefix(stem)
        .is_some_and(|rest| rest.starts_with('.') && rest.ends_with(".tmp"))
}

pub(super) fn next_sequence() -> u64 {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
}

pub(crate) struct TempFile {
    pub(super) path: PathBuf,
    pending: bool,
}

impl TempFile {
    pub(crate) fn unique(directory: &Path, stem: &str) -> Result<(Self, File), SessionError> {
        Self::unique_with_mode(directory, stem, 0o600)
    }

    pub(crate) fn workspace(directory: &Path, stem: &str) -> Result<(Self, File), SessionError> {
        Self::unique_with_mode(directory, stem, 0o666)
    }

    fn unique_with_mode(
        directory: &Path,
        stem: &str,
        mode: u32,
    ) -> Result<(Self, File), SessionError> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        #[cfg(not(unix))]
        let _ = mode;
        loop {
            let path = directory.join(format!(
                ".{stem}.{}.{}.tmp",
                std::process::id(),
                next_sequence()
            ));
            match options.open(&path) {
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

    pub(crate) fn write(
        &self,
        file: &mut File,
        bytes: &[u8],
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        for block in bytes.chunks(IO_BLOCK_BYTES) {
            control.check()?;
            file.write_all(block)
                .map_err(|error| io_error(&self.path, error))?;
        }
        control.check()
    }

    pub(crate) fn sync(&self, file: &File) -> Result<(), SessionError> {
        file.sync_all().map_err(|error| io_error(&self.path, error))
    }

    pub(crate) fn rename(mut self, destination: &Path) -> Result<(), SessionError> {
        fs::rename(&self.path, destination).map_err(|error| io_error(destination, error))?;
        self.pending = false;
        Ok(())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn keep(mut self) {
        self.pending = false;
    }

    pub(crate) fn link_new(self, destination: &Path) -> Result<(), SessionError> {
        self.install_new(destination, fs::hard_link(&self.path, destination))
    }

    fn install_new(&self, destination: &Path, link: io::Result<()>) -> Result<(), SessionError> {
        match link {
            Ok(()) => return Ok(()),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
                ) => {}
            Err(err) => return Err(io_error(destination, err)),
        }
        let mut input = open_file(&self.path, false)?;
        let mut output = File::create_new(destination).map_err(|err| io_error(destination, err))?;
        let result = (|| {
            io::copy(&mut input, &mut output)?;
            output.set_permissions(input.metadata()?.permissions())?;
            output.sync_all()
        })();
        if let Err(err) = result {
            let mut error = io_error(destination, err);
            if fs::symlink_metadata(destination).is_ok_and(|metadata| {
                output.metadata().is_ok_and(|opened| {
                    crate::materialize::paths::same_identity(&metadata, &opened)
                })
            }) && let Err(cleanup) = fs::remove_file(destination)
            {
                error
                    .message
                    .push_str(&format!("; removing incomplete copy failed: {cleanup}"));
            }
            return Err(error);
        }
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

#[test]
fn unsupported_hard_links_copy_without_clobbering() {
    for kind in [io::ErrorKind::Unsupported, io::ErrorKind::PermissionDenied] {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("created.bzi");
        let (temp, mut file) = TempFile::workspace(dir.path(), "module").unwrap();
        file.write_all(b"new").unwrap();
        drop(file);
        temp.install_new(&dest, Err(kind.into())).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        fs::write(&dest, b"external").unwrap();
        assert!(temp.install_new(&dest, Err(kind.into())).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"external");
    }
}
