use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{MutexGuard, RwLockReadGuard, RwLockWriteGuard, TryLockError, TryLockResult};

use baozi_core::SharedBytes;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::history::HeadManifest;
use crate::{SessionArtifactRef, SessionControl, SessionError, SessionErrorKind, SessionHead};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod fs;
mod memory;
mod pins;
#[cfg(test)]
mod tests;

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use fs::{FaultInjector, FaultPoint, FsStore};
pub use memory::MemoryStore;

/// Domain of an immutable object in a session store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    /// Captured recipe source, parameters, and asset lock.
    RecipeRev,
    /// Record on the committed history chain.
    Commit,
    /// Captured asset dependency bytes.
    Asset,
    /// Generated artifact bytes.
    Artifact,
    /// Immutable response to a committed request.
    Receipt,
    /// Lookup table for committed request IDs.
    ReceiptIndex,
}

impl ObjectKind {
    fn tag(self) -> &'static [u8] {
        match self {
            Self::RecipeRev => b"recipe_rev",
            Self::Commit => b"commit",
            Self::Asset => b"asset",
            Self::Artifact => b"artifact",
            Self::Receipt => b"receipt",
            Self::ReceiptIndex => b"receipt_index",
        }
    }
}

/// Computes the lowercase hexadecimal SHA-256 address for an object and its domain.
pub fn object_id(kind: ObjectKind, bytes: &[u8]) -> String {
    let mut hash = object_hash(kind, bytes.len() as u64);
    hash.update(bytes);
    hex(&hash.finalize())
}

fn object_hash(kind: ObjectKind, byte_len: u64) -> Sha256 {
    let mut hash = Sha256::new();
    hash.update(b"baozi-session-obj-v1\0");
    hash.update(kind.tag());
    hash.update(b"\0");
    hash.update(byte_len.to_le_bytes());
    hash
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn check_instance_id(id: &str) -> Result<(), SessionError> {
    if !valid_id(id) {
        return Err(SessionError::new(
            SessionErrorKind::InvalidRequest,
            "store instance ID must be 64 lowercase hexadecimal characters",
        ));
    }
    Ok(())
}

fn check_object_id(id: &str) -> Result<(), SessionError> {
    if !valid_id(id) {
        return Err(SessionError::new(
            SessionErrorKind::StoreCorrupted,
            "invalid CAS object ID",
        ));
    }
    Ok(())
}

fn object_corrupted(id: &str) -> SessionError {
    SessionError::new(
        SessionErrorKind::StoreCorrupted,
        format!("CAS object {id} failed verification"),
    )
}

/// Files or in-memory entries successfully removed by a session sweep.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcReport {
    /// Number of unreachable CAS objects removed.
    pub removed_objects: usize,
    /// Number of ephemeral pins removed.
    pub removed_pins: usize,
    /// Number of abandoned temporary files removed.
    pub removed_temps: usize,
}

/// The storage backend of a session.
#[derive(Debug, Clone)]
pub enum Store {
    /// Process-local storage with shared ownership of its contents.
    Memory(MemoryStore),
    /// Persistent storage in a session directory.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    Fs(FsStore),
}

impl From<MemoryStore> for Store {
    fn from(store: MemoryStore) -> Self {
        Self::Memory(store)
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
impl From<FsStore> for Store {
    fn from(store: FsStore) -> Self {
        Self::Fs(store)
    }
}

impl Store {
    /// Returns the native session directory, if this store has one.
    pub fn root(&self) -> Option<&Path> {
        match self {
            Self::Memory(_) => None,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Self::Fs(store) => Some(store.root()),
        }
    }

    /// Reports whether this store was opened with writes disabled.
    pub fn is_read_only(&self) -> bool {
        match self {
            Self::Memory(_) => false,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Self::Fs(store) => store.is_read_only(),
        }
    }

    /// Snapshots the current committed head under shared locks.
    pub fn head(&self, control: &SessionControl) -> Result<SessionHead, SessionError> {
        let maint = self.maint(false, control)?;
        Ok(maint.commit(false, control)?.read_head()?.public)
    }

    pub(crate) fn new_instance_id(&self) -> Result<String, SessionError> {
        match self {
            Self::Memory(_) => Ok(memory::new_instance_id()),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Self::Fs(store) => store.new_instance_id(),
        }
    }

    pub(crate) fn maint(
        &self,
        exclusive: bool,
        control: &SessionControl,
    ) -> Result<Maintenance<'_>, SessionError> {
        control.check()?;
        let read_only = control.read_only || self.is_read_only();
        check_writable(exclusive && read_only)?;
        let lock = match self {
            Self::Memory(store) => store.lock_maint(exclusive, control)?,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Self::Fs(store) => MaintLock::Fs {
                _file: store.lock_maint(exclusive, control)?,
            },
        };
        Ok(Maintenance {
            store: self,
            _lock: lock,
            exclusive,
            read_only,
        })
    }
}

enum MaintLock<'a> {
    MemoryRead {
        _guard: RwLockReadGuard<'a, ()>,
    },
    MemoryWrite {
        _guard: RwLockWriteGuard<'a, ()>,
    },
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    Fs {
        _file: std::fs::File,
    },
}

enum CommitLock<'a> {
    Memory(MutexGuard<'a, RefCell<HeadManifest>>),
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    Fs {
        store: &'a FsStore,
        _file: std::fs::File,
    },
}

pub(crate) struct Maintenance<'a> {
    store: &'a Store,
    _lock: MaintLock<'a>,
    exclusive: bool,
    read_only: bool,
}

impl Maintenance<'_> {
    pub(crate) fn commit(
        &self,
        exclusive: bool,
        control: &SessionControl,
    ) -> Result<CommitGuard<'_>, SessionError> {
        control.check()?;
        check_writable(exclusive && (self.read_only || control.read_only))?;
        let lock = match self.store {
            Store::Memory(store) => CommitLock::Memory(store.lock_commit(control)?),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => CommitLock::Fs {
                store,
                _file: store.lock_commit(exclusive, control)?,
            },
        };
        Ok(CommitGuard { lock, exclusive })
    }

    pub(crate) fn put_object(
        &self,
        kind: ObjectKind,
        bytes: &[u8],
    ) -> Result<String, SessionError> {
        check_writable(self.read_only)?;
        let id = object_id(kind, bytes);
        match self.store {
            Store::Memory(store) => store.put_object(kind, &id, bytes)?,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.put_object(kind, &id, bytes)?,
        }
        Ok(id)
    }

    pub(crate) fn get_object(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<SharedBytes, SessionError> {
        check_object_id(id)?;
        let bytes = match self.store {
            Store::Memory(store) => store.get_object(id)?,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.get_object(id)?,
        };
        if object_id(kind, &bytes) != id {
            return Err(object_corrupted(id));
        }
        Ok(bytes)
    }

    pub(crate) fn put_json(
        &self,
        kind: ObjectKind,
        value: &impl Serialize,
    ) -> Result<String, SessionError> {
        self.put_object(kind, &encode_json(value)?)
    }

    pub(crate) fn read_json<T: DeserializeOwned>(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<T, SessionError> {
        decode_json(&self.get_object(kind, id)?, id)
    }

    /// A zero limit verifies the entire artifact without returning any of it.
    pub(crate) fn artifact_chunk(
        &self,
        id: &str,
        byte_len: u64,
        raw_sha256: &str,
        offset: u64,
        limit: usize,
    ) -> Result<Vec<u8>, SessionError> {
        check_object_id(id)?;
        let remaining = byte_len.checked_sub(offset).ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::InvalidRequest,
                "artifact offset exceeds its length",
            )
        })?;
        let size = remaining.min(limit as u64) as usize;
        match self.store {
            Store::Memory(_) => {
                let bytes = self.get_object(ObjectKind::Artifact, id)?;
                if bytes.len() as u64 != byte_len || sha256_hex(&bytes) != raw_sha256 {
                    return Err(object_corrupted(id));
                }
                let start = offset as usize;
                Ok(bytes[start..start + size].to_vec())
            }
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.artifact_chunk(id, byte_len, raw_sha256, offset, size),
        }
    }

    /// Snapshot pins while holding COMMIT.
    pub(crate) fn pins(&self, instance_id: &str) -> Result<Vec<SessionArtifactRef>, SessionError> {
        match self.store {
            Store::Memory(store) => store.pins(instance_id),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.pins(instance_id),
        }
    }

    /// Pin staged artifacts while holding exclusive COMMIT.
    pub(crate) fn pin(
        &self,
        instance_id: &str,
        artifacts: &[SessionArtifactRef],
        max_ephemeral_pins: usize,
    ) -> Result<(), SessionError> {
        check_writable(self.read_only)?;
        match self.store {
            Store::Memory(store) => store.pin(instance_id, artifacts, max_ephemeral_pins),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.pin(instance_id, artifacts, max_ephemeral_pins),
        }
    }

    /// Sweep unreachable storage while holding both locks exclusively.
    pub(crate) fn sweep(
        &self,
        instance_id: &str,
        reachable: &BTreeSet<String>,
        clear_pins: bool,
    ) -> Result<GcReport, SessionError> {
        check_writable(self.read_only)?;
        if !self.exclusive {
            return Err(SessionError::new(
                SessionErrorKind::InvalidRequest,
                "sweep requires exclusive maintenance",
            ));
        }
        match self.store {
            Store::Memory(store) => store.sweep(instance_id, reachable, clear_pins),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.sweep(instance_id, reachable, clear_pins),
        }
    }
}

pub(crate) struct CommitGuard<'a> {
    lock: CommitLock<'a>,
    exclusive: bool,
}

impl CommitGuard<'_> {
    pub(crate) fn read_head(&self) -> Result<HeadManifest, SessionError> {
        match &self.lock {
            CommitLock::Memory(head) => Ok(head.borrow().clone()),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            CommitLock::Fs { store, .. } => store.read_head(),
        }
    }

    /// Returns a warning for failures after the new head became visible.
    pub(crate) fn write_head(&self, head: &HeadManifest) -> Result<Option<String>, SessionError> {
        check_writable(!self.exclusive)?;
        match &self.lock {
            CommitLock::Memory(current) => {
                current.replace(head.clone());
                Ok(None)
            }
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            CommitLock::Fs { store, .. } => store.write_head(head),
        }
    }
}

fn check_writable(read_only: bool) -> Result<(), SessionError> {
    if read_only {
        return Err(SessionError::new(
            SessionErrorKind::ReadOnly,
            "session storage is read-only for this operation",
        ));
    }
    Ok(())
}

fn encode_json(value: &impl Serialize) -> Result<Vec<u8>, SessionError> {
    serde_json::to_vec(value).map_err(|error| SessionError::new(SessionErrorKind::Io, error))
}

fn decode_json<T: DeserializeOwned>(bytes: &[u8], source: &str) -> Result<T, SessionError> {
    serde_json::from_slice(bytes).map_err(|error| {
        SessionError::new(
            SessionErrorKind::StoreCorrupted,
            format!("invalid JSON in {source}: {error}"),
        )
    })
}

fn try_memory_lock<T>(result: TryLockResult<T>) -> Result<Option<T>, SessionError> {
    match result {
        Ok(lock) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Poisoned(_)) => Err(memory_lock_error()),
    }
}

fn memory_lock_error() -> SessionError {
    SessionError::new(SessionErrorKind::Io, "in-memory session lock was poisoned")
}

fn lock_timeout(name: &str) -> SessionError {
    SessionError::new(
        SessionErrorKind::LockTimeout,
        format!("timed out acquiring {name}"),
    )
}

#[cfg(not(target_family = "wasm"))]
fn wait_for_lock<T>(
    name: &str,
    control: &SessionControl,
    mut attempt: impl FnMut() -> Result<Option<T>, SessionError>,
) -> Result<T, SessionError> {
    use std::time::{Duration, Instant};

    let start = Instant::now();
    let mut backoff = Duration::from_millis(2);
    loop {
        control.check()?;
        if let Some(lock) = attempt()? {
            return Ok(lock);
        }
        let remaining = control.lock_timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(lock_timeout(name));
        }
        std::thread::sleep(backoff.min(remaining));
        control.check()?;
        if start.elapsed() >= control.lock_timeout {
            return Err(lock_timeout(name));
        }
        backoff = (backoff * 2).min(Duration::from_millis(50));
    }
}

#[cfg(target_family = "wasm")]
fn wait_for_lock<T>(
    name: &str,
    control: &SessionControl,
    attempt: impl FnOnce() -> Result<Option<T>, SessionError>,
) -> Result<T, SessionError> {
    control.check()?;
    // A contended lock cannot make progress by blocking the single Wasm thread.
    attempt()?.ok_or_else(|| lock_timeout(name))
}
