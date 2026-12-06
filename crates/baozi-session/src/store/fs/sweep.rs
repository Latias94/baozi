use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{SessionArtifactRef, SessionError, SessionErrorKind};

use super::FsStore;
use super::paths::{
    TempFile, invalid_path, io_error, read_file, require_dir, require_file, sync_dir,
};
use crate::store::pins::{Pin, updated_pins, validate_artifact};
use crate::store::{GcReport, decode_json, encode_json, valid_id};

impl FsStore {
    pub(in crate::store) fn pins(
        &self,
        instance_id: &str,
    ) -> Result<Vec<SessionArtifactRef>, SessionError> {
        Ok(read_pins(&self.directory("pins")?)?
            .into_iter()
            .filter(|pin| pin.belongs_to(instance_id))
            .map(|pin| pin.artifact)
            .collect())
    }

    pub(in crate::store) fn pin(
        &self,
        instance_id: &str,
        artifacts: &[SessionArtifactRef],
        limit: usize,
    ) -> Result<(), SessionError> {
        let directory = self.directory("pins")?;
        let stage = self.directory("tmp")?;
        let current = read_pins(&directory)?;
        let updated = updated_pins(&current, instance_id, artifacts, limit)?;
        let last = current.last().map_or(0, |pin| pin.sequence);
        let retain: BTreeSet<_> = updated
            .iter()
            .map(|pin| pin.artifact.artifact_id.as_str())
            .collect();
        let mut staged = Vec::new();
        for pin in updated.iter().filter(|pin| pin.sequence > last) {
            let path = pin_path(&directory, &pin.artifact.artifact_id);
            let (temp, mut file) = TempFile::unique(&stage, "pin")?;
            temp.write(&mut file, &encode_json(pin)?)?;
            temp.sync(&file)?;
            drop(file);
            staged.push((temp, path));
        }
        let mut removed = false;
        for pin in current
            .iter()
            .filter(|pin| !retain.contains(pin.artifact.artifact_id.as_str()))
        {
            remove_file(&pin_path(&directory, &pin.artifact.artifact_id))?;
            removed = true;
        }
        if removed {
            sync_dir(&directory)?;
        }
        for (temp, path) in staged {
            temp.rename(&path)?;
        }
        sync_dir(&directory)
    }

    pub(in crate::store) fn sweep(
        &self,
        instance_id: &str,
        reachable: &BTreeSet<String>,
        clear_pins: bool,
    ) -> Result<GcReport, SessionError> {
        // A previous publisher may have renamed HEAD before its directory sync failed.
        // Persist the visible HEAD before deleting anything the previous HEAD could need.
        sync_dir(&self.root)?;
        let pins_dir = self.directory("pins")?;
        let objects = self.directory("objects")?;
        let tmp = self.directory("tmp")?;
        let mut report = GcReport::default();
        let mut pinned = BTreeSet::new();
        if clear_pins {
            for path in pin_files(&pins_dir)? {
                remove_file(&path)?;
                report.removed_pins += 1;
            }
        } else {
            for pin in read_pins(&pins_dir)? {
                if pin.belongs_to(instance_id) {
                    pinned.insert(pin.artifact.object_id);
                } else {
                    remove_file(&pin_path(&pins_dir, &pin.artifact.artifact_id))?;
                    report.removed_pins += 1;
                }
            }
        }
        // Persist pin removals before removing their payloads as well.
        sync_dir(&pins_dir)?;
        report.removed_objects = sweep_objects(&objects, reachable, &pinned)?;

        for entry in fs::read_dir(&tmp).map_err(|error| io_error(&tmp, error))? {
            let path = entry.map_err(|error| io_error(&tmp, error))?.path();
            remove_file(&path)?;
            report.removed_temps += 1;
        }
        sync_dir(&tmp)?;
        for entry in fs::read_dir(&self.root).map_err(|error| io_error(&self.root, error))? {
            let entry = entry.map_err(|error| io_error(&self.root, error))?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".HEAD.") && name.ends_with(".tmp"))
            {
                remove_file(&entry.path())?;
                report.removed_temps += 1;
            }
        }
        sync_dir(&self.root)?;
        Ok(report)
    }
}

fn pin_path(directory: &Path, id: &str) -> PathBuf {
    directory.join(format!("{id}.json"))
}

fn pin_files(directory: &Path) -> Result<Vec<PathBuf>, SessionError> {
    fs::read_dir(directory)
        .map_err(|error| io_error(directory, error))?
        .map(|entry| {
            let entry = entry.map_err(|error| io_error(directory, error))?;
            let path = entry.path();
            if !entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".json"))
                .is_some_and(valid_id)
            {
                return Err(invalid_path(&path, "a pin filename"));
            }
            require_file(&path)?;
            Ok(path)
        })
        .collect()
}

fn read_pins(directory: &Path) -> Result<Vec<Pin>, SessionError> {
    let mut pins = Vec::new();
    for path in pin_files(directory)? {
        let pin: Pin = decode_json(&read_file(&path)?, &path.display().to_string())?;
        validate_artifact(&pin.artifact, &pin.artifact.store_instance_id)?;
        if pin.sequence == 0 || pin_path(directory, &pin.artifact.artifact_id) != path {
            return Err(invalid_path(&path, "a matching pin record"));
        }
        pins.push(pin);
    }
    pins.sort_unstable_by_key(|pin| pin.sequence);
    if pins
        .windows(2)
        .any(|pair| pair[0].sequence == pair[1].sequence)
    {
        return Err(SessionError::new(
            SessionErrorKind::StoreCorrupted,
            "duplicate ephemeral pin sequence",
        ));
    }
    Ok(pins)
}

fn sweep_objects(
    objects: &Path,
    reachable: &BTreeSet<String>,
    pinned: &BTreeSet<String>,
) -> Result<usize, SessionError> {
    let mut removed = 0;
    for entry in fs::read_dir(objects).map_err(|error| io_error(objects, error))? {
        let entry = entry.map_err(|error| io_error(objects, error))?;
        let bucket = entry.path();
        let name = entry.file_name();
        let prefix = name
            .to_str()
            .filter(|name| {
                name.len() == 2
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
            .ok_or_else(|| invalid_path(&bucket, "a CAS bucket"))?;
        require_dir(&bucket)?;
        let initial = removed;
        for entry in fs::read_dir(&bucket).map_err(|error| io_error(&bucket, error))? {
            let entry = entry.map_err(|error| io_error(&bucket, error))?;
            let path = entry.path();
            let name = entry.file_name();
            let id = name
                .to_str()
                .filter(|name| valid_id(name) && name.starts_with(prefix))
                .ok_or_else(|| invalid_path(&path, "a CAS object filename"))?;
            require_file(&path)?;
            if !(reachable.contains(id) || pinned.contains(id)) {
                fs::remove_file(&path).map_err(|error| io_error(&path, error))?;
                removed += 1;
            }
        }
        if removed != initial {
            sync_dir(&bucket)?;
        }
    }
    Ok(removed)
}

fn remove_file(path: &Path) -> Result<(), SessionError> {
    require_file(path)?;
    fs::remove_file(path).map_err(|error| io_error(path, error))
}
