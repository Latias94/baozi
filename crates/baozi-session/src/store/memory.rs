use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use baozi_core::SharedBytes;
use sha2::{Digest, Sha256};

use crate::history::HeadManifest;
use crate::{SessionArtifactRef, SessionControl, SessionError, SessionHead};

use super::pins::{Pin, updated_pins};
use super::{
    GcReport, MaintLock, ObjectKind, ReadLength, Store, check_instance_id, controlled_object_id,
    hex, object_corrupted, try_memory_lock, wait_for_lock,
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

    fn read(&self, control: &SessionControl) -> Result<RwLockReadGuard<'_, Data>, SessionError> {
        wait_for_lock("memory data", control, || {
            try_memory_lock(self.0.data.try_read())
        })
    }

    fn write(&self, control: &SessionControl) -> Result<RwLockWriteGuard<'_, Data>, SessionError> {
        wait_for_lock("memory data", control, || {
            try_memory_lock(self.0.data.try_write())
        })
    }

    pub(super) fn put_object(
        &self,
        kind: ObjectKind,
        id: &str,
        bytes: &[u8],
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let existing = self.read(control)?.objects.get(id).cloned();
        let existing = if let Some(existing) = existing {
            existing
        } else {
            let payload: SharedBytes = bytes.into();
            let mut data = self.write(control)?;
            match data.objects.entry(id.to_owned()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(payload);
                    return Ok(());
                }
            }
        };
        if existing.len() != bytes.len() || controlled_object_id(kind, &existing, control)? != id {
            return Err(object_corrupted(id));
        }
        Ok(())
    }

    pub(super) fn get_object(
        &self,
        kind: ObjectKind,
        id: &str,
        length: ReadLength,
        control: &SessionControl,
    ) -> Result<SharedBytes, SessionError> {
        let bytes = self
            .read(control)?
            .objects
            .get(id)
            .cloned()
            .ok_or_else(|| object_corrupted(id))?;
        if !length.accepts(bytes.len() as u64) || controlled_object_id(kind, &bytes, control)? != id
        {
            return Err(object_corrupted(id));
        }
        Ok(bytes)
    }

    pub(super) fn pins(
        &self,
        instance_id: &str,
        control: &SessionControl,
    ) -> Result<Vec<SessionArtifactRef>, SessionError> {
        let data = self.read(control)?;
        let mut pins = Vec::new();
        for pin in &data.pins {
            control.check()?;
            if pin.belongs_to(instance_id) {
                pins.push(pin.artifact.clone());
            }
        }
        Ok(pins)
    }

    pub(super) fn pin(
        &self,
        instance_id: &str,
        artifacts: &[SessionArtifactRef],
        limit: usize,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let mut data = self.write(control)?;
        let pins = updated_pins(&data.pins, instance_id, artifacts, limit)?;
        control.check()?;
        data.pins = pins;
        Ok(())
    }

    pub(super) fn sweep(
        &self,
        instance_id: &str,
        reachable: &BTreeSet<String>,
        clear_pins: bool,
        control: &SessionControl,
    ) -> Result<GcReport, SessionError> {
        let mut data = self.write(control)?;
        let Data { objects, pins } = &mut *data;
        let pin_count = pins.len();
        let mut active = Vec::new();
        let mut pinned = BTreeSet::new();
        for pin in pins.iter() {
            control.check()?;
            if !clear_pins && pin.belongs_to(instance_id) {
                active.push(pin.clone());
                pinned.insert(pin.artifact.object_id.as_str());
            }
        }
        let mut unreachable = Vec::new();
        for id in objects.keys() {
            control.check()?;
            if !reachable.contains(id) && !pinned.contains(id.as_str()) {
                unreachable.push(id.clone());
            }
        }
        control.check()?;
        *pins = active;
        for id in &unreachable {
            control.check()?;
            objects.remove(id);
        }
        Ok(GcReport {
            removed_objects: unreachable.len(),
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

#[test]
fn contended_data_respects_timeout_and_cancelled_pins() {
    use crate::SessionErrorKind;
    let store = MemoryStore::new();
    let control = SessionControl {
        lock_timeout: std::time::Duration::ZERO,
        ..Default::default()
    };
    let held = store.write(&control).unwrap();
    assert_eq!(
        store.pins("", &control).unwrap_err().kind,
        SessionErrorKind::LockTimeout
    );
    assert_eq!(
        store.pin("", &[], 1, &control).unwrap_err().kind,
        SessionErrorKind::LockTimeout
    );
    drop(held);
    control.cancellation.cancel();
    assert_eq!(
        store.pin("", &[], 1, &control).unwrap_err().kind,
        SessionErrorKind::Cancelled
    );
}
