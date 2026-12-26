use std::cell::RefCell;
use std::collections::BTreeSet;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use std::io::Write;
use std::path::Path;
use std::sync::{MutexGuard, RwLockReadGuard, RwLockWriteGuard, TryLockError, TryLockResult};

use baozi_core::SharedBytes;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::history::HeadManifest;
use crate::{SessionArtifactRef, SessionControl, SessionError, SessionErrorKind, SessionHead};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod fs;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) use fs::paths as disk_paths;
mod memory;
mod pins;
#[cfg(test)]
mod tests;

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub use fs::{FaultInjector, FaultPoint, FsStore};
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
pub(crate) use fs::{checked_root, read_record, stage_record};
pub use memory::MemoryStore;

const MAX_STRUCTURED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_UNSIZED_PAYLOAD_BYTES: u64 = 256 * 1024 * 1024;
const IO_BLOCK_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy)]
enum ReadLength {
    Exact(u64),
    AtMost(u64),
}

impl ReadLength {
    fn accepts(self, byte_len: u64) -> bool {
        match self {
            Self::Exact(expected) => byte_len == expected,
            Self::AtMost(max) => byte_len <= max,
        }
    }
}

/// Domain of an immutable object in a session store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ObjectKind {
    /// Captured recipe source, parameters, and asset lock.
    RecipeRev,
    /// Raw bytes of a module captured by a workspace commit.
    RecipeSource,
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
    /// Native input identities and paths protected during artifact delivery.
    InputProtection,
}

impl ObjectKind {
    fn tag(self) -> &'static [u8] {
        match self {
            Self::RecipeRev => b"recipe_rev",
            Self::RecipeSource => b"recipe_source",
            Self::Commit => b"commit",
            Self::Asset => b"asset",
            Self::Artifact => b"artifact",
            Self::Receipt => b"receipt",
            Self::ReceiptIndex => b"receipt_index",
            Self::InputProtection => b"input_protection",
        }
    }

    fn is_payload(self) -> bool {
        matches!(self, Self::Asset | Self::Artifact)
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

fn controlled_object_id(
    kind: ObjectKind,
    bytes: &[u8],
    control: &SessionControl,
) -> Result<String, SessionError> {
    let mut hash = object_hash(kind, bytes.len() as u64);
    for block in bytes.chunks(IO_BLOCK_BYTES) {
        control.check()?;
        hash.update(block);
    }
    control.check()?;
    Ok(hex(&hash.finalize()))
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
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
#[non_exhaustive]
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

    pub(crate) fn new_instance_id(&self, current: &str) -> Result<String, SessionError> {
        loop {
            let id = match self {
                Self::Memory(_) => memory::new_instance_id(),
                #[cfg(all(feature = "fs", not(target_family = "wasm")))]
                Self::Fs(store) => store.new_instance_id()?,
            };
            if id != current {
                return Ok(id);
            }
        }
    }

    pub(crate) fn maint<'a>(
        &'a self,
        exclusive: bool,
        control: &'a SessionControl,
    ) -> Result<Maintenance<'a>, SessionError> {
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
            control,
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
    control: &'a SessionControl,
}

impl Maintenance<'_> {
    pub(crate) fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub(crate) fn check_cancelled(&self) -> Result<(), SessionError> {
        self.control.check()
    }

    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub(crate) fn workspace_commit(
        &self,
        control: &SessionControl,
    ) -> Result<CommitGuard<'_>, SessionError> {
        let guard = self.commit(false, control)?;
        if let Some(root) = self.store.root()
            && crate::disk_recipe::pending(root)?
        {
            drop(guard);
            if self.read_only {
                return Err(crate::error::corrupt(
                    "unfinished workspace publication requires writable recovery",
                ));
            }
            return self.commit(true, control);
        }
        Ok(guard)
    }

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
        let guard = CommitGuard {
            lock,
            exclusive,
            control: self.control,
        };
        // No publication, GC or generation rotation may pass an unfinished workspace write.
        #[cfg(all(feature = "fs", not(target_family = "wasm")))]
        if exclusive
            && let Some(root) = self.store.root()
            && crate::disk_recipe::pending(root)?
        {
            crate::disk_recipe::reconcile(self, root, &guard.read_head()?, control)?;
        }
        Ok(guard)
    }

    pub(crate) fn put_object(
        &self,
        kind: ObjectKind,
        bytes: &[u8],
    ) -> Result<String, SessionError> {
        check_writable(self.read_only)?;
        check_structured_size(kind, bytes.len())?;
        let id = controlled_object_id(kind, bytes, self.control)?;
        match self.store {
            Store::Memory(store) => store.put_object(kind, &id, bytes, self.control)?,
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.put_object(kind, &id, bytes, self.control)?,
        }
        Ok(id)
    }

    pub(crate) fn get_object(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<SharedBytes, SessionError> {
        let max = if kind.is_payload() {
            MAX_UNSIZED_PAYLOAD_BYTES
        } else {
            MAX_STRUCTURED_BYTES
        };
        self.get_object_with_length(kind, id, ReadLength::AtMost(max), self.control)
    }

    pub(crate) fn get_object_sized(
        &self,
        kind: ObjectKind,
        id: &str,
        byte_len: u64,
        control: &SessionControl,
    ) -> Result<SharedBytes, SessionError> {
        if !kind.is_payload() && byte_len > MAX_STRUCTURED_BYTES {
            return Err(object_corrupted(id));
        }
        self.get_object_with_length(kind, id, ReadLength::Exact(byte_len), control)
    }

    fn get_object_with_length(
        &self,
        kind: ObjectKind,
        id: &str,
        length: ReadLength,
        control: &SessionControl,
    ) -> Result<SharedBytes, SessionError> {
        control.check()?;
        check_object_id(id)?;
        match self.store {
            Store::Memory(store) => store.get_object(kind, id, length, control),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.get_object(kind, id, length, control),
        }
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
        let value = decode_json(&self.get_object(kind, id)?, id)?;
        self.control.check()?;
        Ok(value)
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
        let remaining = byte_len.checked_sub(offset).ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::InvalidRequest,
                "artifact offset exceeds its length",
            )
        })?;
        let end = offset + remaining.min(limit as u64);
        let mut bytes = Vec::new();
        self.visit_data(
            ObjectKind::Artifact,
            id,
            byte_len,
            raw_sha256,
            self.control,
            |position, block| {
                let from = position.max(offset);
                let to = (position + block.len() as u64).min(end);
                if from < to {
                    bytes.extend_from_slice(
                        &block[(from - position) as usize..(to - position) as usize],
                    );
                }
                Ok(())
            },
        )?;
        Ok(bytes)
    }

    /// Streams to private staging. The caller publishes the staged bytes only after verification.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub(crate) fn copy_artifact(
        &self,
        id: &str,
        byte_len: u64,
        raw_sha256: &str,
        writer: &mut dyn Write,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        self.visit_data(
            ObjectKind::Artifact,
            id,
            byte_len,
            raw_sha256,
            control,
            |_, block| Ok(writer.write_all(block)?),
        )
    }

    pub(crate) fn verify_data(
        &self,
        kind: ObjectKind,
        id: &str,
        byte_len: u64,
        raw_sha256: &str,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        self.visit_data(kind, id, byte_len, raw_sha256, control, |_, _| Ok(()))
    }

    fn visit_data(
        &self,
        kind: ObjectKind,
        id: &str,
        byte_len: u64,
        raw_sha256: &str,
        control: &SessionControl,
        mut on_block: impl FnMut(u64, &[u8]) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        control.check()?;
        check_object_id(id)?;
        let mut raw = Sha256::new();
        let mut visit = |position, block: &[u8]| {
            raw.update(block);
            on_block(position, block)
        };
        match self.store {
            Store::Memory(store) => {
                let data = store.get_object(kind, id, ReadLength::Exact(byte_len), control)?;
                let mut position = 0;
                for block in data.chunks(IO_BLOCK_BYTES) {
                    control.check()?;
                    visit(position, block)?;
                    position += block.len() as u64;
                }
            }
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.visit_object(kind, id, byte_len, control, visit)?,
        }
        control.check()?;
        if hex(&raw.finalize()) != raw_sha256 {
            return Err(object_corrupted(id));
        }
        Ok(())
    }

    /// Snapshot pins while holding COMMIT.
    pub(crate) fn pins(&self, instance_id: &str) -> Result<Vec<SessionArtifactRef>, SessionError> {
        match self.store {
            Store::Memory(store) => store.pins(instance_id, self.control),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.pins(instance_id, self.control),
        }
    }

    /// Pin staged artifacts while holding exclusive COMMIT.
    pub(crate) fn pin(
        &self,
        instance_id: &str,
        artifacts: &[SessionArtifactRef],
        max_ephemeral_pins: usize,
    ) -> Result<Option<String>, SessionError> {
        check_writable(self.read_only)?;
        match self.store {
            Store::Memory(store) => {
                self.control.check()?;
                store.pin(instance_id, artifacts, max_ephemeral_pins, self.control)?;
                Ok(None)
            }
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.pin(instance_id, artifacts, max_ephemeral_pins, self.control),
        }
    }

    /// Sweep unreachable storage while holding both locks exclusively.
    pub(crate) fn sweep(
        &self,
        instance_id: &str,
        reachable: &BTreeSet<String>,
        clear_pins: bool,
        control: &SessionControl,
    ) -> Result<GcReport, SessionError> {
        control.check()?;
        check_writable(self.read_only)?;
        if !self.exclusive {
            return Err(SessionError::new(
                SessionErrorKind::InvalidRequest,
                "sweep requires exclusive maintenance",
            ));
        }
        match self.store {
            Store::Memory(store) => store.sweep(instance_id, reachable, clear_pins, control),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            Store::Fs(store) => store.sweep(instance_id, reachable, clear_pins, control),
        }
    }
}

pub(crate) struct CommitGuard<'a> {
    lock: CommitLock<'a>,
    exclusive: bool,
    control: &'a SessionControl,
}

impl CommitGuard<'_> {
    pub(crate) fn read_head(&self) -> Result<HeadManifest, SessionError> {
        self.control.check()?;
        match &self.lock {
            CommitLock::Memory(head) => Ok(head.borrow().clone()),
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            CommitLock::Fs { store, .. } => store.read_head(self.control),
        }
    }

    /// Returns a warning for failures after the new head became visible.
    pub(crate) fn write_head(&self, head: &HeadManifest) -> Result<Option<String>, SessionError> {
        check_writable(!self.exclusive)?;
        self.control.check()?;
        match &self.lock {
            CommitLock::Memory(current) => {
                current.replace(head.clone());
                Ok(None)
            }
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            CommitLock::Fs { store, .. } => store.write_head(head, self.control),
        }
    }
}

fn check_structured_size(kind: ObjectKind, byte_len: usize) -> Result<(), SessionError> {
    if !kind.is_payload() && byte_len as u64 > MAX_STRUCTURED_BYTES {
        return Err(structured_size_error());
    }
    Ok(())
}

fn structured_size_error() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "structured session record exceeds the 64 MiB storage limit",
    )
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
pub(crate) fn wait_for_lock<T>(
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
            control.check()?;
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
pub(crate) fn wait_for_lock<T>(
    name: &str,
    control: &SessionControl,
    attempt: impl FnOnce() -> Result<Option<T>, SessionError>,
) -> Result<T, SessionError> {
    control.check()?;
    // A contended lock cannot make progress by blocking the single Wasm thread.
    attempt()?.ok_or_else(|| lock_timeout(name))
}
