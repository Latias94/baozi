use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::store::GcReport;
use crate::store::pins::{Pin, updated_pins, validate_artifact};
use crate::store::valid_id;
use crate::{SessionArtifactRef, SessionControl, SessionError, SessionErrorKind};

use super::paths::{invalid_path, io_error, metadata, remove_file, sync_dir, temp_name};
use super::{FaultPoint, FsStore, publication_warning, read_record, stage_record};

const INDEX: &str = "INDEX";

impl FsStore {
    pub(in crate::store) fn pins(
        &self,
        instance_id: &str,
        control: &SessionControl,
    ) -> Result<Vec<SessionArtifactRef>, SessionError> {
        let mut artifacts = Vec::new();
        for pin in read_pins(&self.directory("pins")?, control)? {
            control.check()?;
            if pin.belongs_to(instance_id) {
                artifacts.push(pin.artifact);
            }
        }
        Ok(artifacts)
    }

    pub(in crate::store) fn pin(
        &self,
        instance_id: &str,
        artifacts: &[SessionArtifactRef],
        limit: usize,
        control: &SessionControl,
    ) -> Result<Option<String>, SessionError> {
        let directory = self.directory("pins")?;
        let current = read_pins(&directory, control)?;
        let updated = updated_pins(&current, instance_id, artifacts, limit)?;
        self.publish_pins(&directory, &updated, control)
    }

    fn publish_pins(
        &self,
        directory: &Path,
        pins: &[Pin],
        control: &SessionControl,
    ) -> Result<Option<String>, SessionError> {
        let index = directory.join(INDEX);
        let temp = stage_record(directory, INDEX, &pins, control)?;
        self.inject(FaultPoint::BeforePinIndexRename)?;
        control.check()?;
        // A single replacement publishes the new pins and their evictions together.
        temp.rename(&index)?;
        let result = self
            .inject(FaultPoint::AfterPinIndexRenameBeforeDirSync)
            .and_then(|()| sync_dir(directory));
        Ok(publication_warning("pin index", result))
    }

    pub(super) fn sweep_pins(
        &self,
        instance_id: &str,
        clear_pins: bool,
        control: &SessionControl,
        report: &mut GcReport,
    ) -> Result<BTreeSet<String>, SessionError> {
        let directory = self.directory("pins")?;
        let mut active = Vec::new();
        let mut pinned = BTreeSet::new();
        for pin in read_pins(&directory, control)? {
            control.check()?;
            if !clear_pins && pin.belongs_to(instance_id) {
                pinned.insert(pin.artifact.object_id.clone());
                active.push(pin);
            } else {
                report.removed_pins += 1;
            }
        }
        if report.removed_pins > 0
            && let Some(warning) = self.publish_pins(&directory, &active, control)?
        {
            return Err(SessionError::new(SessionErrorKind::Io, warning));
        }
        // Persist a visible index before discarding its legacy fallback or evicted payloads.
        sync_dir(&directory)?;
        let has_index = metadata(&directory.join(INDEX))?.is_some();
        for entry in fs::read_dir(&directory).map_err(|error| io_error(&directory, error))? {
            control.check()?;
            let entry = entry.map_err(|error| io_error(&directory, error))?;
            let name = entry.file_name();
            if temp_name(&name, INDEX) {
                remove_file(&entry.path())?;
                report.removed_temps += 1;
            } else if has_index && legacy_id(&name).is_some() {
                remove_file(&entry.path())?;
            }
        }
        sync_dir(&directory)?;
        Ok(pinned)
    }
}

fn read_pins(directory: &Path, control: &SessionControl) -> Result<Vec<Pin>, SessionError> {
    let index = directory.join(INDEX);
    let pins = if metadata(&index)?.is_some() {
        read_record(&index, control)?
    } else {
        read_legacy_pins(directory, control)?
    };
    let mut previous = 0;
    let mut ids = BTreeSet::new();
    for pin in &pins {
        control.check()?;
        validate_artifact(&pin.artifact, &pin.artifact.store_instance_id)?;
        if pin.sequence <= previous || !ids.insert(pin.artifact.artifact_id.as_str()) {
            return Err(invalid_path(&index, "distinct pins in sequence order"));
        }
        previous = pin.sequence;
    }
    Ok(pins)
}

fn read_legacy_pins(directory: &Path, control: &SessionControl) -> Result<Vec<Pin>, SessionError> {
    let mut pins = Vec::new();
    for entry in fs::read_dir(directory).map_err(|error| io_error(directory, error))? {
        control.check()?;
        let entry = entry.map_err(|error| io_error(directory, error))?;
        let name = entry.file_name();
        if temp_name(&name, INDEX) {
            continue;
        }
        let path = entry.path();
        let id = legacy_id(&name).ok_or_else(|| invalid_path(&path, "a pin filename"))?;
        let pin: Pin = read_record(&path, control)?;
        if pin.artifact.artifact_id != id {
            return Err(invalid_path(&path, "a matching pin record"));
        }
        pins.push(pin);
    }
    pins.sort_unstable_by_key(|pin| pin.sequence);
    Ok(pins)
}

fn legacy_id(name: &std::ffi::OsStr) -> Option<&str> {
    name.to_str()?
        .strip_suffix(".json")
        .filter(|id| valid_id(id))
}
