use std::hash::{BuildHasher, RandomState};
use std::path::Path;

use crate::{
    AssetIngest, BaselineEditPlan, DiskRecipeObservation, DiskRecipeSnapshot, EditOp, EditRequest,
    HistoryRequest, QueryKind, Session, SessionControl, SessionError, SessionReceipt,
    SessionRequest,
};

impl Session {
    /// Runs a session request against a host-authorized canonical BZI entry and its directory.
    /// Writable sessions absorb disk edits before serving the request. Status and summary also
    /// report invalid sources in read-only sessions. History remains accessible during source
    /// failures, and `write_module` validates its overlay before any synchronization.
    pub fn execute_workspace(
        &self,
        request: SessionRequest,
        entry: &Path,
        control: &SessionControl,
    ) -> Result<SessionReceipt, SessionError> {
        let read_only = control.read_only || self.store.is_read_only();
        if matches!(request, SessionRequest::Query(QueryKind::Describe { .. }))
            || (read_only && !matches!(request, SessionRequest::Query(QueryKind::Summary { .. })))
        {
            return self.execute(request, control);
        }
        let request = match request {
            SessionRequest::Edit(edit)
                if edit
                    .ops
                    .iter()
                    .any(|op| matches!(op, EditOp::WriteModule { .. })) =>
            {
                let module_control = capture_control(entry, control);
                return self.execute_module_edit(edit, entry, &module_control);
            }
            request => request,
        };
        let rejected = self.refresh_disk_recipe(entry, control)?;
        match &request {
            SessionRequest::History(
                HistoryRequest::Undo { .. }
                | HistoryRequest::Redo { .. }
                | HistoryRequest::Rollback { .. },
            ) if rejected.is_some() => {
                // Publish the invalidation with history, preserving the entry and bound overrides.
                self.mutate(request, None, control, false, Some(entry))
            }
            SessionRequest::History(_) => self.execute(request, control),
            SessionRequest::Edit(edit) if edit.ops.iter().any(EditOp::has_bzi_payload) => {
                self.mutate(request, None, control, false, Some(entry))
            }
            _ => match rejected {
                Some(receipt) => Ok(receipt),
                None => self.execute(request, control),
            },
        }
    }

    /// Synchronizes an authorized canonical BZI entry with the committed session.
    /// Returns the rejected receipt when disk sources fail verification. A read-only session
    /// checks the disk sources without publishing a new revision.
    pub fn refresh_disk_recipe(
        &self,
        entry: &Path,
        control: &SessionControl,
    ) -> Result<Option<SessionReceipt>, SessionError> {
        let (head, binding) = self.disk_recipe_state(control)?;
        let snapshot =
            match DiskRecipeSnapshot::observe(entry, binding.as_ref(), self.budget(), control)? {
                DiskRecipeObservation::Unchanged => return Ok(None),
                DiskRecipeObservation::Invalid {
                    fingerprint,
                    diagnostic,
                } => {
                    return Ok(Some(diagnostic.into_receipt(head, &fingerprint)));
                }
                DiskRecipeObservation::Changed(snapshot) => snapshot,
            };
        if control.read_only || self.store.is_read_only() {
            return Ok(None);
        }
        let mut sync_control = capture_control(entry, control);
        sync_control
            .input_paths
            .extend(snapshot.input_paths().map(Path::to_owned));
        let nonce = RandomState::new().hash_one(head.commit_seq);
        let mut edit = EditRequest::new(
            format!("external-sync-{nonce:016x}"),
            head.expected(),
            vec![],
        );
        edit.message = Some("external_sync".into());
        edit.asset_ingest = Some(AssetIngest {
            asset_root: sync_control.asset_root.clone(),
            ..AssetIngest::default()
        });
        let receipt = self.execute_edit_with_baseline_plan(edit, &sync_control, false, |_| {
            Ok(
                BaselineEditPlan::new(vec![snapshot.replacement.clone()], None)
                    .with_disk_recipe(Some(snapshot.binding.clone())),
            )
        })?;
        Ok(receipt.rejected().then_some(receipt))
    }
}

fn capture_control(entry: &Path, control: &SessionControl) -> SessionControl {
    let mut capture = control.clone();
    // Only synchronization and module writes use the recipe directory as an asset grant.
    if capture.asset_root.is_none() {
        capture.asset_root = entry.parent().map(Path::to_owned);
    }
    capture
}

#[cfg(test)]
mod tests;
