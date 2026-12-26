use std::{
    fs,
    io::{self, BufWriter, Read, Write},
    path::Path,
    sync::{Arc, Mutex, PoisonError, TryLockError, Weak},
};

use baozi_core::Scene;

#[cfg(test)]
use crate::ExportErrorKind;
use crate::options::check_cancelled;
use crate::util::is_output_filename;
use crate::{CancellationToken, ExportError, ExportOptions, ExportReport, SidecarPolicy};

use super::{Exporter, StagedWriteError, asset_error};

impl Exporter {
    /// Writes the primary asset and any sibling resources to a native directory.
    ///
    /// The primary is staged on the first nonempty write or after successful empty encoding.
    /// Existing sidecars are reused when their contents are identical. Set [`SidecarPolicy::Overwrite`]
    /// to replace conflicting regular sidecar files by atomic rename.
    /// Publication and rollback are serialized per canonical directory within the process. Coordinate separate
    /// processes writing to the same directory. On failure, the exporter attempts to restore
    /// replaced sidecars and remove newly created sidecars. A failed restore leaves the original
    /// in a `.baozi-sidecar-*` directory alongside the output.
    /// Cancellation is honored through staging and reuse checks until the first sidecar is
    /// created or replaced. If no sidecar changes, cancellation is checked immediately before
    /// publishing the primary.
    pub fn export_to_file(
        &self,
        path: impl AsRef<Path>,
        scene: &Scene,
    ) -> Result<ExportReport, ExportError> {
        self.export_to_file_with(path, scene, &self.options)
    }

    /// Exports native files with the supplied options in place of the defaults.
    pub fn export_to_file_with(
        &self,
        path: impl AsRef<Path>,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let path = path.as_ref();
        let raw_filename = path
            .as_os_str()
            .as_encoded_bytes()
            .rsplit(|&byte| std::path::is_separator(char::from(byte)))
            .next();
        if matches!(raw_filename, Some(b"" | b".")) {
            return Err(ExportError::invalid_data(
                "expected an output filename without a trailing separator or dot component",
            ));
        }
        let name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or_else(|| ExportError::invalid_data("expected a UTF-8 output filename"))?;
        if !is_output_filename(name) {
            return Err(ExportError::invalid_data(
                "expected a sibling output filename",
            ));
        }
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let (format, mut context) = self.prepare(name, scene, true, options)?;
        let mut primary = StagedPrimary {
            path,
            directory,
            file: None,
        };
        let encoded = super::encode_to_writer(format, scene, &mut context, &mut primary);
        let primary = primary.finish(name, encoded)?;
        context.report_progress("publish", None)?;
        let policy = options
            .option::<SidecarPolicy>()
            .copied()
            .unwrap_or_default();
        publish_files(
            directory,
            context.sidecars.as_deref().unwrap_or_default(),
            context.cancellation(),
            |name, bytes, checkpoint| persist_sibling(directory, name, bytes, policy, checkpoint),
            || {
                primary
                    .persist(path)
                    .map(|_| ())
                    .map_err(|error| asset_error(name, error.error))
            },
        )?;
        options.report_progress(name, "complete", Some(1.0));
        Ok(context.into_report(format.info()))
    }
}

struct StagedPrimary<'a> {
    path: &'a Path,
    directory: &'a Path,
    file: Option<io::Result<BufWriter<tempfile::NamedTempFile>>>,
}

impl StagedPrimary<'_> {
    fn open(path: &Path, directory: &Path) -> io::Result<BufWriter<tempfile::NamedTempFile>> {
        if path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir())
        {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        tempfile::NamedTempFile::new_in(directory).map(BufWriter::new)
    }

    fn writer(&mut self) -> io::Result<&mut BufWriter<tempfile::NamedTempFile>> {
        self.file
            .get_or_insert_with(|| Self::open(self.path, self.directory))
            .as_mut()
            .map_err(|error| StagedWriteError::mark(error.kind().into()))
    }

    fn finish(
        self,
        name: &str,
        encoded: Result<(), ExportError>,
    ) -> Result<tempfile::NamedTempFile, ExportError> {
        let writer = match (encoded, self.file) {
            (Err(error), file) => {
                return Err(
                    error.map_io(|source| match source.downcast::<StagedWriteError>() {
                        Ok(source) => {
                            asset_error(name, file.and_then(Result::err).unwrap_or(source.0))
                        }
                        Err(source) => source.into(),
                    }),
                );
            }
            (Ok(()), Some(file)) => file,
            (Ok(()), None) => Self::open(self.path, self.directory),
        }
        .map_err(|source| asset_error(name, source))?;
        writer
            .into_inner()
            .map_err(|error| asset_error(name, error.into_error()))
    }
}

impl Write for StagedPrimary<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        self.writer()?.write(bytes).map_err(StagedWriteError::mark)
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.writer()?
            .write_all(bytes)
            .map_err(StagedWriteError::mark)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.file {
            Some(Ok(writer)) => writer.flush().map_err(StagedWriteError::mark),
            Some(Err(error)) => Err(StagedWriteError::mark(error.kind().into())),
            None => Ok(()),
        }
    }
}

enum SidecarChange {
    Created,
    Replaced(SidecarBackup),
}

struct SidecarBackup {
    directory: tempfile::TempDir,
    path: std::path::PathBuf,
    #[cfg(windows)]
    clear_readonly: bool,
}

impl SidecarBackup {
    fn keep(&mut self) {
        self.directory.disable_cleanup(true);
        #[cfg(windows)]
        {
            self.clear_readonly = false;
        }
    }
}

#[cfg(windows)]
impl Drop for SidecarBackup {
    #[allow(clippy::permissions_set_readonly_false)] // This implementation is Windows-only.
    fn drop(&mut self) {
        if self.clear_readonly
            && let Ok(metadata) = fs::symlink_metadata(&self.path)
            && check_regular_sidecar(&metadata).is_ok()
        {
            let mut permissions = metadata.permissions();
            if permissions.readonly() {
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&self.path, permissions);
            }
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum DirLockKey {
    #[cfg(unix)]
    Unix(u64, u64),
    #[cfg(not(unix))]
    Path(std::path::PathBuf),
}

fn dir_lock_key(directory: &Path) -> io::Result<DirLockKey> {
    let path = fs::canonicalize(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&path)?;
        return Ok(DirLockKey::Unix(meta.dev(), meta.ino()));
    }
    #[cfg(not(unix))]
    Ok(DirLockKey::Path(path))
}

fn publication_lock(directory: &Path) -> Result<Arc<Mutex<()>>, ExportError> {
    use std::collections::BTreeMap;
    static LOCKS: Mutex<BTreeMap<DirLockKey, Weak<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let key = dir_lock_key(directory)?;
    let mut locks = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(lock) = locks.get(&key).and_then(Weak::upgrade) {
        return Ok(lock);
    }
    locks.retain(|_, lock| lock.strong_count() > 0);
    let lock = Arc::new(Mutex::new(()));
    locks.insert(key, Arc::downgrade(&lock));
    Ok(lock)
}

fn publish_files(
    directory: &Path,
    sidecars: &[(String, crate::context::SidecarBytes)],
    cancellation: &CancellationToken,
    persist_sidecar: impl Fn(
        &str,
        &[u8],
        &dyn Fn() -> Result<(), ExportError>,
    ) -> Result<Option<SidecarChange>, ExportError>,
    publish_primary: impl FnOnce() -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    // Never hold the registry mutex while waiting for a competing publisher.
    let lock = publication_lock(directory)?;
    let _publication = loop {
        check_cancelled(cancellation)?;
        match lock.try_lock() {
            Ok(guard) => break guard,
            Err(TryLockError::Poisoned(err)) => break err.into_inner(),
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(2))
            }
        }
    };
    let mut changes = Vec::with_capacity(sidecars.len());
    let commit = (|| {
        for (name, bytes) in sidecars {
            let checkpoint = || {
                if changes.is_empty() {
                    check_cancelled(cancellation)
                } else {
                    Ok(())
                }
            };
            if let Some(change) = persist_sidecar(name, bytes.as_slice(), &checkpoint)? {
                changes.push((name, change));
            }
        }
        if changes.is_empty() {
            check_cancelled(cancellation)?;
        }
        publish_primary()
    })();
    if commit.is_err() {
        for (name, change) in changes.into_iter().rev() {
            let path = directory.join(name);
            match change {
                SidecarChange::Created => {
                    let _ = fs::remove_file(path);
                }
                SidecarChange::Replaced(mut backup) => {
                    if fs::rename(&backup.path, path).is_err() {
                        // Retain the original for recovery if the restore fails.
                        backup.keep();
                    }
                }
            }
        }
    }
    commit
}

const FILE_CHUNK_BYTES: usize = 1024 * 1024;

fn persist_sibling(
    directory: &Path,
    name: &str,
    bytes: &[u8],
    policy: SidecarPolicy,
    checkpoint: &dyn Fn() -> Result<(), ExportError>,
) -> Result<Option<SidecarChange>, ExportError> {
    let write_error = |source| asset_error(name, source);
    checkpoint()?;
    let mut staged = tempfile::NamedTempFile::new_in(directory).map_err(write_error)?;
    for chunk in bytes.chunks(FILE_CHUNK_BYTES) {
        checkpoint()?;
        staged.write_all(chunk).map_err(write_error)?;
    }
    checkpoint()?;

    let path = directory.join(name);
    let tempfile::PersistError {
        file: staged,
        error,
    } = match staged.persist_noclobber(&path) {
        Ok(_) => return Ok(Some(SidecarChange::Created)),
        Err(error) => error,
    };
    checkpoint()?;
    if error.kind() != io::ErrorKind::AlreadyExists {
        return Err(write_error(error));
    }
    let metadata = path.symlink_metadata().map_err(write_error)?;
    if !metadata.is_file() {
        return Err(write_error(error));
    }
    if metadata.len() == bytes.len() as u64 && sidecar_matches(&path, name, bytes, checkpoint)? {
        return Ok(None);
    }
    if policy == SidecarPolicy::ReuseIdentical {
        return Err(write_error(error));
    }

    checkpoint()?;
    let backup = backup_sidecar(directory, &path, name, checkpoint)?;
    checkpoint()?;
    staged
        .persist(path)
        .map_err(|error| write_error(error.error))?;
    Ok(Some(SidecarChange::Replaced(backup)))
}

fn sidecar_matches(
    path: &Path,
    name: &str,
    bytes: &[u8],
    checkpoint: &dyn Fn() -> Result<(), ExportError>,
) -> Result<bool, ExportError> {
    let read_error = |source| asset_error(name, source);
    let (mut file, metadata) = open_regular_sidecar(path, true).map_err(read_error)?;
    if metadata.len() != bytes.len() as u64 {
        return Ok(false);
    }
    let mut buffer = [0; 8192];
    for chunk in bytes.chunks(buffer.len()) {
        checkpoint()?;
        file.read_exact(&mut buffer[..chunk.len()])
            .map_err(read_error)?;
        if chunk != &buffer[..chunk.len()] {
            return Ok(false);
        }
    }
    checkpoint()?;
    match file.read_exact(&mut buffer[..1]) {
        Err(eof) if eof.kind() == io::ErrorKind::UnexpectedEof => Ok(true),
        Err(source) => Err(read_error(source)),
        Ok(()) => Ok(false),
    }
}

fn open_regular_sidecar(path: &Path, read_contents: bool) -> io::Result<(fs::File, fs::Metadata)> {
    let mut options = fs::OpenOptions::new();
    options.read(read_contents);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        if !read_contents {
            options.access_mode(0);
        }
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    check_regular_sidecar(&metadata)?;
    Ok((file, metadata))
}

fn check_regular_sidecar(metadata: &fs::Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
    }
    if !metadata.is_file() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok(())
}

fn backup_sidecar(
    directory: &Path,
    path: &Path,
    name: &str,
    checkpoint: &dyn Fn() -> Result<(), ExportError>,
) -> Result<SidecarBackup, ExportError> {
    let backup_error = |source| asset_error(name, source);
    let metadata = path.symlink_metadata().map_err(backup_error)?;
    check_regular_sidecar(&metadata).map_err(backup_error)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".baozi-sidecar-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let directory = builder.tempdir_in(directory).map_err(backup_error)?;
    let backup = SidecarBackup {
        path: directory.path().join(name),
        directory,
        #[cfg(windows)]
        clear_readonly: false,
    };
    #[cfg(unix)]
    if fs::hard_link(path, &backup.path).is_ok() {
        use std::os::unix::fs::MetadataExt;

        let saved = fs::symlink_metadata(&backup.path).map_err(backup_error)?;
        check_regular_sidecar(&saved).map_err(backup_error)?;
        if saved.dev() != metadata.dev() || saved.ino() != metadata.ino() {
            return Err(backup_error(io::ErrorKind::AlreadyExists.into()));
        }
        return Ok(backup);
    }
    #[cfg(windows)]
    if !metadata.permissions().readonly() {
        let (original, actual) = open_regular_sidecar(path, false).map_err(backup_error)?;
        if !actual.permissions().readonly() && fs::hard_link(path, &backup.path).is_ok() {
            let (saved, _) = open_regular_sidecar(&backup.path, false).map_err(backup_error)?;
            let original = same_file::Handle::from_file(original).map_err(backup_error)?;
            let saved = same_file::Handle::from_file(saved).map_err(backup_error)?;
            if original != saved {
                return Err(backup_error(io::ErrorKind::AlreadyExists.into()));
            }
            return Ok(backup);
        }
    }

    let (mut original, metadata) = open_regular_sidecar(path, true).map_err(backup_error)?;
    #[cfg(windows)]
    let mut backup = backup;
    let mut saved = fs::File::create_new(&backup.path).map_err(backup_error)?;
    let chunk_bytes = FILE_CHUNK_BYTES as u64;
    loop {
        checkpoint()?;
        let copied =
            io::copy(&mut (&mut original).take(chunk_bytes), &mut saved).map_err(backup_error)?;
        if copied < chunk_bytes {
            break;
        }
    }
    let permissions = metadata.permissions();
    #[cfg(windows)]
    {
        // Only an independent backup may have its readonly bit cleared during cleanup.
        backup.clear_readonly = permissions.readonly();
    }
    saved.set_permissions(permissions).map_err(backup_error)?;
    Ok(backup)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod staged_primary_tests {
    use super::*;

    #[test]
    fn midstream_write_and_flush_preserve_the_primary_name_and_source() {
        assert_primary_asset_error(|primary| primary.write_all(b"larger than the buffer"));
        assert_primary_asset_error(|primary| {
            primary.write_all(b"buffer").unwrap();
            primary.flush()
        });
    }

    #[test]
    fn finish_preserves_the_primary_name_and_source_on_buffered_write_failure() {
        assert_primary_asset_error(|primary| {
            primary.write_all(b"buffer").unwrap();
            Ok(())
        });
    }

    fn assert_primary_asset_error(encode: impl FnOnce(&mut StagedPrimary<'_>) -> io::Result<()>) {
        let folder = tempfile::tempdir().unwrap();
        let name = "model.bundle";
        let path = folder.path().join(name);
        let staged = tempfile::NamedTempFile::new_in(folder.path()).unwrap();
        let read_only = fs::File::open(staged.path()).unwrap();
        let mut file = tempfile::NamedTempFile::from_parts(read_only, staged.into_temp_path());
        let expected = file.write(b"cannot write").unwrap_err();
        let mut primary = StagedPrimary {
            path: &path,
            directory: folder.path(),
            file: Some(Ok(BufWriter::with_capacity(8, file))),
        };
        let encoded = encode(&mut primary).map_err(ExportError::from);
        let error = primary.finish(name, encoded).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::Asset { name: asset, source }
                if asset == name && source.kind() == expected.kind()
                    && source.raw_os_error() == expected.raw_os_error()
                    && source.to_string() == expected.to_string()),
            "{error:?}"
        );
        assert_eq!(folder.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn publication_wait_is_local_to_the_directory_and_cancellable() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let lock = publication_lock(a.path()).unwrap();
    let _held = lock.lock().unwrap();
    assert!(Arc::ptr_eq(
        &lock,
        &publication_lock(&a.path().join(".")).unwrap()
    ));
    let token = CancellationToken::new();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            publish_files(
                a.path(),
                &[],
                &token,
                |_, _, _| unreachable!(),
                || panic!("cancelled"),
            )
        });
        let start = std::time::Instant::now();
        while Arc::strong_count(&lock) < 2 {
            assert!(start.elapsed().as_secs() < 5);
            std::thread::yield_now();
        }
        publish_files(b.path(), &[], &token, |_, _, _| unreachable!(), || Ok(())).unwrap();
        token.cancel();
        assert!(matches!(
            waiting.join().unwrap().unwrap_err().kind(),
            ExportErrorKind::Cancelled
        ));
    });
}
