use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::store::{GcReport, valid_id};
use crate::{SessionControl, SessionError};

use super::paths::{
    invalid_path, io_error, remove_file, require_dir, require_file, sync_dir, temp_name,
};
use super::{FaultPoint, FsStore};

impl FsStore {
    pub(in crate::store) fn sweep(
        &self,
        instance_id: &str,
        reachable: &BTreeSet<String>,
        clear_pins: bool,
        control: &SessionControl,
    ) -> Result<GcReport, SessionError> {
        // A previous publisher may have renamed HEAD before its directory sync failed.
        // Persist the visible HEAD before deleting anything the previous HEAD could need.
        sync_dir(&self.root)?;
        self.inject(FaultPoint::BeforeSweep)?;
        control.check()?;
        let mut report = GcReport::default();
        let pinned = self.sweep_pins(instance_id, clear_pins, control, &mut report)?;
        sweep_objects(
            &self.directory("objects")?,
            reachable,
            &pinned,
            control,
            &mut report,
        )?;

        let tmp = self.directory("tmp")?;
        for entry in fs::read_dir(&tmp).map_err(|error| io_error(&tmp, error))? {
            control.check()?;
            let path = entry.map_err(|error| io_error(&tmp, error))?.path();
            remove_file(&path)?;
            report.removed_temps += 1;
        }
        sync_dir(&tmp)?;
        for entry in fs::read_dir(&self.root).map_err(|error| io_error(&self.root, error))? {
            control.check()?;
            let entry = entry.map_err(|error| io_error(&self.root, error))?;
            if temp_name(&entry.file_name(), "HEAD")
                || temp_name(&entry.file_name(), "PUBLISH.json")
            {
                remove_file(&entry.path())?;
                report.removed_temps += 1;
            }
        }
        sync_dir(&self.root)?;
        control.check()?;
        Ok(report)
    }
}

fn sweep_objects(
    objects: &Path,
    reachable: &BTreeSet<String>,
    pinned: &BTreeSet<String>,
    control: &SessionControl,
    report: &mut GcReport,
) -> Result<(), SessionError> {
    for entry in fs::read_dir(objects).map_err(|error| io_error(objects, error))? {
        control.check()?;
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
        let initial = (report.removed_objects, report.removed_temps);
        for entry in fs::read_dir(&bucket).map_err(|error| io_error(&bucket, error))? {
            control.check()?;
            let entry = entry.map_err(|error| io_error(&bucket, error))?;
            let path = entry.path();
            let name = entry.file_name();
            if temp_name(&name, "object") {
                remove_file(&path)?;
                report.removed_temps += 1;
                continue;
            }
            let id = name
                .to_str()
                .filter(|name| valid_id(name) && name.starts_with(prefix))
                .ok_or_else(|| invalid_path(&path, "a CAS object filename"))?;
            require_file(&path)?;
            if !(reachable.contains(id) || pinned.contains(id)) {
                fs::remove_file(&path).map_err(|error| io_error(&path, error))?;
                report.removed_objects += 1;
            }
        }
        if (report.removed_objects, report.removed_temps) != initial {
            sync_dir(&bucket)?;
        }
    }
    Ok(())
}
