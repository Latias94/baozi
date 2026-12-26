use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use baozi_model::ModelErrorKind;
use baozi_model::recipe::text::format_source_bzi_with_control;

use super::{DiskWrite, Target};
use crate::disk_recipe::native::{Capture, WorkspaceTree, disk_changed};
use crate::{DiskRecipeBinding, DiskRecipeDiagnostic, SessionBudget, SessionControl, SessionError};

impl DiskWrite {
    // Validate the very bytes that Change::check will compare again at install time.
    // A broken entry must not hide a valid unsaved edit in a sibling module, and a
    // broken or missing sibling module must not mask valid unsaved edits in the entry.
    pub(crate) fn protect_history(
        &mut self,
        current: &WorkspaceTree,
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let entry = &current.binding.entry;
        // An unused, explicitly authored module can be deleted without breaking the graph.
        // A missing imported file, in contrast, is a repairable broken graph.
        for id in &current.binding.written_paths {
            let path = self.files.root_dir().join(id);
            let exists = match self.changes.get(&path) {
                Some(change) => change.before.is_some(),
                None => path.try_exists()?,
            };
            if exists != current.sources.contains_key(id)
                && !current
                    .binding
                    .module_paths
                    .iter()
                    .any(|import| current.aliases.get(import).unwrap_or(import) == id)
            {
                return Err(disk_changed());
            }
        }
        for (id, committed) in &current.sources {
            let path = self.files.root_dir().join(id);
            if !self.changes.contains_key(&path) {
                if !path.try_exists()? {
                    continue;
                }
                let target = Target::canonical(&self.files, id)?;
                self.add(target, None, true, control)?;
                let change = self.changes.get_mut(&path).expect("captured path");
                change.after.clone_from(&change.before);
            }
            let Some(before) = self.changes[&path]
                .before
                .as_ref()
                .filter(|bytes| *bytes != committed)
            else {
                continue;
            };
            let Ok(source) = std::str::from_utf8(before) else {
                continue;
            };
            let validation = if &path == entry {
                validate_entry_against_siblings(
                    &self.files,
                    source,
                    current,
                    entry,
                    budget,
                    control,
                )
            } else {
                format_source_bzi_with_control(
                    source,
                    &budget.model,
                    &budget.text_parse_budget(),
                    crate::revision::bzi_control(control),
                )
                .map(|_| ())
            };
            control.check()?;
            match validation {
                Ok(()) => return Err(disk_changed()),
                Err(error) => {
                    DiskRecipeDiagnostic::from_disk_error(id, error, control)?;
                }
            }
        }
        Ok(())
    }

    // Protect an entry when history has no prior WorkspaceTree snapshot for it.
    pub(crate) fn protect_unbound_entry(
        &mut self,
        entry: &Path,
        binding: Option<&DiskRecipeBinding>,
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let Some(change) = self.changes.get(entry) else {
            return Ok(());
        };
        if change.before == change.after {
            return Ok(());
        }
        let Some(before) = change.before.as_deref() else {
            return Ok(());
        };
        let Ok(source) = std::str::from_utf8(before) else {
            return Ok(());
        };
        let params = binding.map_or(&[][..], |b| b.params.as_slice());
        let capture = Capture::new(&self.files, budget, control);
        match capture.parse(source, params, budget) {
            Ok(_) => {
                // If disk still matches the recorded HEAD binding fingerprint, it has no
                // unsaved external edits. Otherwise refuse to overwrite valid source.
                if let Some(binding) = binding
                    && !binding.fingerprint.is_empty()
                    && let Ok(tree) = capture.into_tree(entry, source, params, &[], true)
                    && tree.binding.fingerprint == binding.fingerprint
                {
                    return Ok(());
                }
                Err(disk_changed())
            }
            Err(error) => {
                let id = super::relative_path(self.files.root_dir(), entry)?;
                DiskRecipeDiagnostic::from_disk_error(&id, error, control)?;
                Ok(())
            }
        }
    }
}

fn validate_entry_against_siblings(
    files: &baozi_model::recipe::text::FsModuleResolver,
    source: &str,
    current: &WorkspaceTree,
    entry: &Path,
    budget: &SessionBudget,
    control: &SessionControl,
) -> Result<(), baozi_model::recipe::text::TextError> {
    let live = Capture::new(files, budget, control)
        .parse(source, &current.binding.params, budget)
        .map(|_| ());
    let Err(error) = live else {
        return Ok(());
    };
    if error.error.kind != ModelErrorKind::InvalidRecipe {
        return Err(error);
    }
    // Re-check against committed sibling snapshots so a broken or missing imported
    // module on disk cannot mask valid unsaved edits in the entry file itself.
    let committed_overlay: BTreeMap<PathBuf, String> = current
        .sources
        .iter()
        .filter_map(|(id, bytes)| {
            let path = files.root_dir().join(id);
            if path == entry {
                return None;
            }
            let text = std::str::from_utf8(bytes).ok()?;
            Some((path, text.to_owned()))
        })
        .collect();
    if !committed_overlay.is_empty() {
        let mut capture = Capture::new(files, budget, control);
        capture.use_overlay(&committed_overlay);
        if capture
            .parse(source, &current.binding.params, budget)
            .is_ok()
        {
            return Ok(());
        }
    }
    Err(error)
}
