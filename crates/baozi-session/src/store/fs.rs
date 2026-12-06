use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::history::{HeadManifest, reachable};
use crate::{SessionControl, SessionError, SessionErrorKind};

use super::{Store, check_instance_id, decode_json, encode_json, wait_for_lock};
use paths::{
    TempFile, checked_root, io_error, open_file, read_file, require_dir, require_file, sync_dir,
};

mod objects;
mod paths;
mod sweep;

const FORMAT: &[u8] = b"baozi-session-v1\n";
const MAINT: &str = "MAINT.lock";
const COMMIT: &str = "COMMIT.lock";
const LAYOUT_DIRS: [&str; 3] = ["objects", "pins", "tmp"];

/// An injectable failure boundary in native object installation or head publication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultPoint {
    /// Object staging bytes have been written but the staging file has not been synced.
    AfterObjectWriteBeforeSync,
    /// A new object bucket exists but its parent directory has not been synced.
    AfterBucketCreateBeforeParentSync,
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

/// A persistent content-addressed session directory with interprocess locking.
#[derive(Clone)]
pub struct FsStore {
    root: PathBuf,
    read_only: bool,
    fault_injector: Option<Arc<dyn FaultInjector>>,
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
        Self::init_inner(root.as_ref(), None)
    }

    /// Initializes an empty session with an explicit 64-character lowercase hexadecimal generation ID.
    pub fn init_with_instance_id(
        root: impl AsRef<Path>,
        instance_id: impl Into<String>,
    ) -> Result<Self, SessionError> {
        let instance_id = instance_id.into();
        check_instance_id(&instance_id)?;
        Self::init_inner(root.as_ref(), Some(instance_id))
    }

    fn init_inner(root: &Path, instance_id: Option<String>) -> Result<Self, SessionError> {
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
        }
        for (name, bytes) in [("FORMAT", FORMAT), (MAINT, &[][..]), (COMMIT, &[][..])] {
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
        let (temp, mut file) = TempFile::create(root.join(".HEAD.init.tmp"))?;
        temp.write(
            &mut file,
            &encode_json(&HeadManifest::genesis(instance_id))?,
        )?;
        temp.sync(&file)?;
        drop(file);
        temp.rename(&root.join("HEAD"))?;
        for name in LAYOUT_DIRS {
            sync_dir(&root.join(name))?;
        }
        sync_dir(&root)?;
        if created && let Some(parent) = root.parent() {
            sync_dir(parent)?;
        }
        Ok(Self {
            root,
            read_only: false,
            fault_injector: None,
        })
    }

    /// Opens an existing session and validates its committed object graph.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, SessionError> {
        Self::open_mode(root.as_ref(), false)
    }

    /// Opens and validates an existing session using only read handles and shared locks.
    pub fn open_read_only(root: impl AsRef<Path>) -> Result<Self, SessionError> {
        Self::open_mode(root.as_ref(), true)
    }

    fn open_mode(root: &Path, read_only: bool) -> Result<Self, SessionError> {
        let root = checked_root(root, false)?;
        let root = fs::canonicalize(&root).map_err(|error| io_error(&root, error))?;
        let store = Self {
            root,
            read_only,
            fault_injector: None,
        };
        let handle = Store::from(store.clone());
        let control = SessionControl::default();
        let maint = handle.maint(false, &control)?;
        let head = maint.commit(false, &control)?.read_head()?;
        if read_file(&store.root.join("FORMAT"))? != FORMAT {
            return Err(SessionError::new(
                SessionErrorKind::StoreCorrupted,
                "invalid session FORMAT marker",
            ));
        }
        for name in LAYOUT_DIRS {
            store.directory(name)?;
        }
        reachable(&maint, &head)?;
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
        wait_for_lock(name, control, || {
            let result = if exclusive {
                file.try_lock()
            } else {
                file.try_lock_shared()
            };
            match result {
                Ok(()) => Ok(Some(())),
                Err(TryLockError::WouldBlock) => Ok(None),
                Err(TryLockError::Error(error)) => Err(io_error(&path, error)),
            }
        })?;
        Ok(file)
    }

    pub(super) fn read_head(&self) -> Result<HeadManifest, SessionError> {
        decode_json(&read_file(&self.root.join("HEAD"))?, "HEAD")
    }

    pub(super) fn write_head(&self, head: &HeadManifest) -> Result<Option<String>, SessionError> {
        let path = self.root.join("HEAD");
        require_file(&path)?;
        let (temp, mut file) = TempFile::unique(&self.root, "HEAD")?;
        temp.write(&mut file, &encode_json(head)?)?;
        self.inject(FaultPoint::AfterHeadTmpWriteBeforeHeadSync)?;
        temp.sync(&file)?;
        drop(file);
        self.inject(FaultPoint::AfterHeadSyncBeforeRename)?;
        temp.rename(&path)?;

        let after_publish = self
            .inject(FaultPoint::AfterHeadRenameBeforeDirSync)
            .and_then(|()| sync_dir(&self.root))
            .and_then(|()| self.inject(FaultPoint::AfterHeadCommitBeforeReturn));
        Ok(after_publish
            .err()
            .map(|error| format!("HEAD was published: {error}")))
    }

    fn directory(&self, name: &str) -> Result<PathBuf, SessionError> {
        let path = self.root.join(name);
        require_dir(&path)?;
        Ok(path)
    }

    fn inject(&self, point: FaultPoint) -> Result<(), SessionError> {
        if let Some(injector) = &self.fault_injector {
            injector.check(point).map_err(|error| {
                SessionError::new(SessionErrorKind::Io, format!("{point:?}: {error}"))
            })?;
        }
        Ok(())
    }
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
