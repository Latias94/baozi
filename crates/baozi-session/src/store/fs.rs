use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::history::{HeadManifest, reachable};
use crate::{SessionControl, SessionError, SessionErrorKind};

use super::{
    MAX_STRUCTURED_BYTES, ReadLength, Store, check_instance_id, decode_json, encode_json,
    structured_size_error, wait_for_lock,
};
pub(crate) use paths::checked_root;
use paths::{TempFile, io_error, open_file, read_file, require_dir, require_file, sync_dir};

mod objects;
pub(crate) mod paths;
mod pins;
mod sweep;
#[cfg(test)]
mod tests;

const FORMAT: &[u8] = b"baozi-session-v1\n";
const MAINT: &str = "MAINT.lock";
const COMMIT: &str = "COMMIT.lock";
const INSTALL: &str = "INSTALL.lock";
const LAYOUT_DIRS: [&str; 3] = ["objects", "pins", "tmp"];

/// An injectable failure boundary in native object installation or head publication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FaultPoint {
    /// Object staging bytes have been written but the staging file has not been synced.
    AfterObjectWriteBeforeSync,
    /// A new object bucket exists but its parent directory has not been synced.
    AfterBucketCreateBeforeParentSync,
    /// A hard-link installation is about to be attempted. An Unsupported error selects copying.
    BeforeObjectHardLink,
    /// The private same-bucket copy is written but has not been synced or published.
    AfterObjectCopyBeforeSync,
    /// The installed object is durable and no head staging file has been written yet.
    AfterObjectSyncBeforeHeadTmp,
    /// Head staging bytes have been written but the staging file has not been synced.
    AfterHeadTmpWriteBeforeHeadSync,
    /// The head staging file is durable and the previous head is still visible.
    AfterHeadSyncBeforeRename,
    /// The new head is visible but the session directory has not been synced yet.
    AfterHeadRenameBeforeDirSync,
    /// The new head has been published and directory sync has completed where supported.
    AfterHeadCommitBeforeReturn,
    /// A complete pin index is synced and about to replace the previous index.
    BeforePinIndexRename,
    /// The new pin index is visible but its directory has not been synced yet.
    AfterPinIndexRenameBeforeDirSync,
    /// The initial head is visible but the session directory has not been synced yet.
    AfterInitHeadRenameBeforeDirSync,
    /// Cleanup holds exclusive locks and has validated and synced the visible head.
    BeforeSweep,
}

/// Supplies I/O failures at selected boundaries for crash and visibility testing.
pub trait FaultInjector: Send + Sync {
    /// Returns an injected error, or allows the operation to continue.
    fn check(&self, point: FaultPoint) -> io::Result<()>;
}

impl<F> FaultInjector for F
where
    F: Fn(FaultPoint) -> io::Result<()> + Send + Sync,
{
    fn check(&self, point: FaultPoint) -> io::Result<()> {
        self(point)
    }
}

/// A persistent content-addressed session directory for cooperating processes on a single host.
///
/// Use a trusted local filesystem with file locking and atomic rename. The session directory
/// and its ancestors must be protected from external changes while the store is in use.
/// Directory sync is attempted on Unix. Other platforms rely on their filesystem's durability.
#[derive(Clone)]
pub struct FsStore {
    root: PathBuf,
    read_only: bool,
    fault_injector: Option<Arc<dyn FaultInjector>>,
    initialization_warning: Option<String>,
}

impl fmt::Debug for FsStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FsStore")
            .field("root", &self.root)
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

impl FsStore {
    /// Initializes a new directory or an existing empty directory with a fresh generation ID.
    pub fn init(root: impl AsRef<Path>) -> Result<Self, SessionError> {
        Self::init_inner(root.as_ref(), None, None)
    }

    /// Initializes an empty session with an explicit 64-character lowercase hexadecimal generation ID.
    pub fn init_with_instance_id(
        root: impl AsRef<Path>,
        instance_id: impl Into<String>,
    ) -> Result<Self, SessionError> {
        let instance_id = instance_id.into();
        check_instance_id(&instance_id)?;
        Self::init_inner(root.as_ref(), Some(instance_id), None)
    }

    fn init_inner(
        root: &Path,
        instance_id: Option<String>,
        fault_injector: Option<Arc<dyn FaultInjector>>,
    ) -> Result<Self, SessionError> {
        let root = checked_root(root, true)?;
        let created = match fs::create_dir(&root) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(io_error(&root, error)),
        };
        require_dir(&root)?;
        let root = fs::canonicalize(&root).map_err(|error| io_error(&root, error))?;
        if fs::read_dir(&root)
            .map_err(|error| io_error(&root, error))?
            .next()
            .transpose()?
            .is_some()
        {
            return Err(SessionError::new(
                SessionErrorKind::InvalidRequest,
                "session initialization requires an empty directory",
            ));
        }
        let instance_id = match instance_id {
            Some(id) => id,
            None => native_instance_id(&root)?,
        };
        for name in LAYOUT_DIRS {
            let path = root.join(name);
            fs::create_dir(&path).map_err(|error| io_error(&path, error))?;
            sync_dir(&path)?;
        }
        for (name, bytes) in [
            ("FORMAT", FORMAT),
            (MAINT, &[][..]),
            (COMMIT, &[][..]),
            (INSTALL, &[][..]),
        ] {
            let path = root.join(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|error| io_error(&path, error))?;
            file.write_all(bytes)
                .and_then(|()| file.sync_all())
                .map_err(|error| io_error(&path, error))?;
        }
        // Persist the prerequisites before publishing a head that can be opened.
        sync_dir(&root)?;
        let mut store = Self {
            root,
            read_only: false,
            fault_injector,
            initialization_warning: None,
        };
        let control = SessionControl::default();
        let temp = stage_record(
            &store.root,
            "HEAD",
            &HeadManifest::genesis(instance_id),
            &control,
        )?;
        temp.rename(&store.root.join("HEAD"))?;

        let finish = || {
            store.inject(FaultPoint::AfterInitHeadRenameBeforeDirSync)?;
            sync_dir(&store.root)?;
            if created && let Some(parent) = store.root.parent() {
                sync_dir(parent)?;
            }
            Ok::<_, SessionError>(())
        };
        store.initialization_warning = publication_warning("initial HEAD", finish());
        Ok(store)
    }

    /// Opens an existing session and validates its committed object graph. An unfinished
    /// workspace publish is reconciled against the visible HEAD before returning.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, SessionError> {
        Self::open_with_control(root, false, &SessionControl::default())
    }

    /// Opens and validates an existing session using only read handles and shared locks.
    /// Pending workspace recovery requires a writable open.
    pub fn open_read_only(root: impl AsRef<Path>) -> Result<Self, SessionError> {
        Self::open_with_control(root, true, &SessionControl::default())
    }

    /// Opens and validates a session with caller-supplied cancellation and lock timeouts.
    /// A read-only handle uses only read handles and shared locks.
    pub fn open_with_control(
        root: impl AsRef<Path>,
        read_only: bool,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        control.check()?;
        let root = checked_root(root.as_ref(), false)?;
        let root = fs::canonicalize(&root).map_err(|error| io_error(&root, error))?;
        let store = Self {
            root,
            read_only,
            fault_injector: None,
            initialization_warning: None,
        };
        let handle = Store::from(store.clone());
        let maint = handle.maint(false, control)?;
        if read_file(
            &store.root.join("FORMAT"),
            ReadLength::Exact(FORMAT.len() as u64),
            control,
        )? != FORMAT
        {
            return Err(SessionError::new(
                SessionErrorKind::StoreCorrupted,
                "invalid session FORMAT marker",
            ));
        }
        for name in LAYOUT_DIRS {
            store.directory(name)?;
        }
        let head = maint.workspace_commit(control)?.read_head()?;
        reachable(&maint, &head, control)?;
        Ok(store)
    }

    /// Returns the canonical session directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reports whether this handle was opened with writes disabled.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Returns a durability warning from initialization, if publishing the initial head raised one.
    pub fn durability_warning(&self) -> Option<&str> {
        self.initialization_warning.as_deref()
    }

    /// Snapshots the current committed head.
    pub fn head(&self, control: &SessionControl) -> Result<crate::SessionHead, SessionError> {
        Store::from(self.clone()).head(control)
    }

    /// Returns a handle that calls the given injector at publication boundaries.
    pub fn with_fault_injector(mut self, injector: impl FaultInjector + 'static) -> Self {
        self.fault_injector = Some(Arc::new(injector));
        self
    }

    pub(super) fn new_instance_id(&self) -> Result<String, SessionError> {
        native_instance_id(&self.root)
    }

    pub(super) fn lock_maint(
        &self,
        exclusive: bool,
        control: &SessionControl,
    ) -> Result<File, SessionError> {
        checked_root(&self.root, false)?;
        self.lock(MAINT, exclusive, control)
    }

    pub(super) fn lock_commit(
        &self,
        exclusive: bool,
        control: &SessionControl,
    ) -> Result<File, SessionError> {
        self.lock(COMMIT, exclusive, control)
    }

    fn lock(
        &self,
        name: &str,
        exclusive: bool,
        control: &SessionControl,
    ) -> Result<File, SessionError> {
        control.check()?;
        let path = self.root.join(name);
        let file = open_file(&path, exclusive)?;
        lock_file(file, &path, name, exclusive, control)
    }

    fn lock_install(&self, control: &SessionControl) -> Result<File, SessionError> {
        control.check()?;
        let path = self.root.join(INSTALL);
        // Older stores did not have this lock. Its identity is stable once created.
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => open_file(&path, true)?,
            Err(error) => return Err(io_error(&path, error)),
        };
        lock_file(file, &path, INSTALL, true, control)
    }

    pub(super) fn read_head(&self, control: &SessionControl) -> Result<HeadManifest, SessionError> {
        read_record(&self.root.join("HEAD"), control)
    }

    pub(super) fn write_head(
        &self,
        head: &HeadManifest,
        control: &SessionControl,
    ) -> Result<Option<String>, SessionError> {
        let path = self.root.join("HEAD");
        require_file(&path)?;
        let (temp, mut file) = TempFile::unique(&self.root, "HEAD")?;
        temp.write(&mut file, &encode_record(head)?, control)?;
        self.inject(FaultPoint::AfterHeadTmpWriteBeforeHeadSync)?;
        temp.sync(&file)?;
        drop(file);
        self.inject(FaultPoint::AfterHeadSyncBeforeRename)?;
        control.check()?;
        temp.rename(&path)?;

        let after_publish = self
            .inject(FaultPoint::AfterHeadRenameBeforeDirSync)
            .and_then(|()| sync_dir(&self.root))
            .and_then(|()| self.inject(FaultPoint::AfterHeadCommitBeforeReturn));
        Ok(publication_warning("HEAD", after_publish))
    }

    fn directory(&self, name: &str) -> Result<PathBuf, SessionError> {
        let path = self.root.join(name);
        require_dir(&path)?;
        Ok(path)
    }

    fn inject(&self, point: FaultPoint) -> Result<(), SessionError> {
        self.inject_io(point)
            .map_err(|error| SessionError::new(SessionErrorKind::Io, format!("{point:?}: {error}")))
    }

    fn inject_io(&self, point: FaultPoint) -> io::Result<()> {
        if let Some(injector) = &self.fault_injector {
            injector.check(point)?;
        }
        Ok(())
    }
}

fn lock_file(
    file: File,
    path: &Path,
    name: &str,
    exclusive: bool,
    control: &SessionControl,
) -> Result<File, SessionError> {
    wait_for_lock(name, control, || {
        let result = if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };
        match result {
            Ok(()) => Ok(Some(())),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(io_error(path, error)),
        }
    })?;
    Ok(file)
}

fn encode_record(value: &impl serde::Serialize) -> Result<Vec<u8>, SessionError> {
    let bytes = encode_json(value)?;
    if bytes.len() as u64 > MAX_STRUCTURED_BYTES {
        return Err(structured_size_error());
    }
    Ok(bytes)
}

pub(crate) fn stage_record(
    directory: &Path,
    stem: &str,
    value: &impl serde::Serialize,
    control: &SessionControl,
) -> Result<TempFile, SessionError> {
    let (temp, mut file) = TempFile::unique(directory, stem)?;
    temp.write(&mut file, &encode_record(value)?, control)?;
    temp.sync(&file)?;
    Ok(temp)
}

pub(crate) fn read_record<T: serde::de::DeserializeOwned>(
    path: &Path,
    control: &SessionControl,
) -> Result<T, SessionError> {
    let bytes = read_file(path, ReadLength::AtMost(MAX_STRUCTURED_BYTES), control)?;
    let record = decode_json(&bytes, &path.display().to_string())?;
    control.check()?;
    Ok(record)
}

fn publication_warning(name: &str, result: Result<(), SessionError>) -> Option<String> {
    result
        .err()
        .map(|error| format!("{name} was published: {error}"))
}

#[cfg(unix)]
fn native_instance_id(_root: &Path) -> Result<String, SessionError> {
    use std::io::Read;

    let mut entropy = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut entropy)?;
    Ok(super::sha256_hex(&entropy))
}

#[cfg(not(unix))]
fn native_instance_id(root: &Path) -> Result<String, SessionError> {
    use std::hash::{BuildHasher, RandomState};
    use std::time::{Instant, SystemTime};

    use sha2::{Digest, Sha256};

    let entropy = (
        root,
        SystemTime::now(),
        Instant::now(),
        std::process::id(),
        paths::next_sequence(),
    );
    let mut hash = Sha256::new();
    hash.update(b"baozi-session-native-instance-v1\0");
    for _ in 0..4 {
        hash.update(RandomState::new().hash_one(entropy).to_le_bytes());
    }
    Ok(super::hex(&hash.finalize()))
}
