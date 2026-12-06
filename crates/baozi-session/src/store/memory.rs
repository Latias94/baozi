use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use baozi_core::SharedBytes;
use sha2::{Digest, Sha256};

use crate::history::HeadManifest;
use crate::{SessionArtifactRef, SessionControl, SessionError, SessionHead};

use super::pins::{Pin, updated_pins};
use super::{
    GcReport, MaintLock, ObjectKind, Store, check_instance_id, hex, memory_lock_error,
    object_corrupted, object_id, try_memory_lock, wait_for_lock,
};

/// In-memory session storage that can be shared across handles and used on WebAssembly.
#[derive(Debug, Clone)]
pub struct MemoryStore(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    maint: RwLock<()>,
    commit: Mutex<RefCell<HeadManifest>>,
    data: RwLock<Data>,
}

#[derive(Debug)]
struct Data {
    objects: BTreeMap<String, SharedBytes>,
    pins: Vec<Pin>,
}

impl MemoryStore {
    /// Creates an empty store with a fresh process-local generation ID.
    pub fn new() -> Self {
        Self::empty(new_instance_id())
    }

    /// Creates an empty store with an explicit 64-character lowercase hexadecimal generation ID.
    pub fn with_instance_id(instance_id: impl Into<String>) -> Result<Self, SessionError> {
        let instance_id = instance_id.into();
        check_instance_id(&instance_id)?;
        Ok(Self::empty(instance_id))
    }

    fn empty(instance_id: String) -> Self {
        let data = Data {
            objects: BTreeMap::new(),
            pins: Vec::new(),
        };
        Self(Arc::new(Inner {
            maint: RwLock::new(()),
            commit: Mutex::new(RefCell::new(HeadManifest::genesis(instance_id))),
            data: RwLock::new(data),
        }))
    }

    /// Snapshots the current committed head.
    pub fn head(&self, control: &SessionControl) -> Result<SessionHead, SessionError> {
        Store::from(self.clone()).head(control)
    }

    pub(super) fn lock_maint(
        &self,
        exclusive: bool,
        control: &SessionControl,
    ) -> Result<MaintLock<'_>, SessionError> {
        if exclusive {
            wait_for_lock("MAINT.lock", control, || {
                Ok(try_memory_lock(self.0.maint.try_write())?
                    .map(|_guard| MaintLock::MemoryWrite { _guard }))
            })
        } else {
            wait_for_lock("MAINT.lock", control, || {
                Ok(try_memory_lock(self.0.maint.try_read())?
                    .map(|_guard| MaintLock::MemoryRead { _guard }))
            })
        }
    }

    pub(super) fn lock_commit(
        &self,
        control: &SessionControl,
    ) -> Result<MutexGuard<'_, RefCell<HeadManifest>>, SessionError> {
        wait_for_lock("COMMIT.lock", control, || {
            try_memory_lock(self.0.commit.try_lock())
        })
    }

    pub(super) fn put_object(
        &self,
        kind: ObjectKind,
        id: &str,
        bytes: &[u8],
    ) -> Result<(), SessionError> {
        let existing = {
            let mut data = self.0.data.write().map_err(|_| memory_lock_error())?;
            if let Some(existing) = data.objects.get(id) {
                existing.clone()
            } else {
                data.objects.insert(id.to_owned(), bytes.into());
                return Ok(());
            }
        };
        if existing.len() != bytes.len() || object_id(kind, &existing) != id {
            return Err(object_corrupted(id));
        }
        Ok(())
    }

    pub(super) fn get_object(&self, id: &str) -> Result<SharedBytes, SessionError> {
        self.0
            .data
            .read()
            .map_err(|_| memory_lock_error())?
            .objects
            .get(id)
            .cloned()
            .ok_or_else(|| object_corrupted(id))
    }

    pub(super) fn pins(&self, instance_id: &str) -> Result<Vec<SessionArtifactRef>, SessionError> {
        Ok(self
            .0
            .data
            .read()
            .map_err(|_| memory_lock_error())?
            .pins
            .iter()
            .filter(|pin| pin.belongs_to(instance_id))
            .map(|pin| pin.artifact.clone())
            .collect())
    }

    pub(super) fn pin(
        &self,
        instance_id: &str,
        artifacts: &[SessionArtifactRef],
        limit: usize,
    ) -> Result<(), SessionError> {
        let mut data = self.0.data.write().map_err(|_| memory_lock_error())?;
        data.pins = updated_pins(&data.pins, instance_id, artifacts, limit)?;
        Ok(())
    }

    pub(super) fn sweep(
        &self,
        instance_id: &str,
        reachable: &BTreeSet<String>,
        clear_pins: bool,
    ) -> Result<GcReport, SessionError> {
        let mut data = self.0.data.write().map_err(|_| memory_lock_error())?;
        let Data { objects, pins } = &mut *data;
        let pin_count = pins.len();
        pins.retain(|pin| !clear_pins && pin.belongs_to(instance_id));
        let pinned: BTreeSet<_> = pins
            .iter()
            .map(|pin| pin.artifact.object_id.as_str())
            .collect();
        let initial = objects.len();
        objects.retain(|id, _| reachable.contains(id) || pinned.contains(id.as_str()));
        Ok(GcReport {
            removed_objects: initial - objects.len(),
            removed_pins: pin_count - pins.len(),
            removed_temps: 0,
        })
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) fn new_instance_id() -> String {
    static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
    let mut hash = Sha256::new();
    hash.update(b"baozi-session-memory-instance-v1\0");
    hash.update(sequence.to_le_bytes());
    hex(&hash.finalize())
}
