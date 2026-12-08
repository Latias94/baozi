use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};

use baozi::session::{
    AssetIngest, BaselineEditPlan, DiskRecipeSnapshot, EditOp, EditRequest, Session,
    SessionControl, SessionError, SessionErrorKind, SessionReceipt, SessionRequest,
};

use super::roots::AuthorizedRoots;

pub(super) fn entry(path: &Path) -> Result<PathBuf, SessionError> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bzi"))
    {
        return Err(SessionError::new(
            SessionErrorKind::InvalidRequest,
            "--recipe requires a .bzi entry file",
        ));
    }
    Ok(path.canonicalize()?)
}

pub(super) fn execute(
    request: SessionRequest,
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
) -> Result<SessionReceipt, SessionError> {
    let entry = refresh(session, control, roots, None)?;
    if let SessionRequest::Edit(edit) = &request
        && edit
            .ops
            .iter()
            .any(|op| matches!(op, EditOp::WriteModule { .. }))
        && !control.read_only
    {
        let entry = entry.ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::PathExcluded,
                "write_module requires an authorized bound disk recipe",
            )
        })?;
        let SessionRequest::Edit(edit) = request else {
            unreachable!()
        };
        let mut module_control = control.clone();
        module_control.asset_root = roots.disk_root(&entry)?;
        return session.execute_module_edit(edit, &entry, &module_control);
    }
    session.execute(request, control)
}

pub(super) fn refresh(
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
    explicit: Option<&Path>,
) -> Result<Option<PathBuf>, SessionError> {
    if control.read_only {
        return Ok(None);
    }
    let (head, binding) = session.disk_recipe_state(control)?;
    let Some(entry) = explicit.or_else(|| binding.as_ref().map(|binding| binding.entry.as_path()))
    else {
        return Ok(None);
    };
    let Some(asset_root) = roots.disk_root(entry)? else {
        return Ok(None);
    };
    let prior = binding.as_ref().filter(|binding| binding.entry == entry);
    let params = prior.map_or(&[][..], |binding| binding.params.as_slice());
    let snapshot = DiskRecipeSnapshot::load(entry, params, session.budget(), control)?;
    if prior != Some(&snapshot.binding) {
        let mut sync_control = control.clone();
        sync_control
            .input_paths
            .extend(snapshot.input_paths().map(Path::to_owned));
        sync_control.asset_root = Some(asset_root.clone());
        let nonce = RandomState::new().hash_one(head.commit_seq);
        let mut edit = EditRequest::new(
            format!("external-sync-{nonce:016x}"),
            head.expected(),
            vec![],
        );
        edit.message = Some("external_sync".into());
        edit.asset_ingest = Some(AssetIngest {
            asset_root: Some(asset_root),
            ..AssetIngest::default()
        });
        let receipt =
            session.execute_edit_with_baseline_plan(edit, &sync_control, false, |_| {
                Ok(
                    BaselineEditPlan::new(vec![snapshot.replacement.clone()], None)
                        .with_disk_recipe(Some(snapshot.binding.clone())),
                )
            })?;
        if let Some(gate) = receipt.gate_failures.first() {
            return Err(SessionError::new(
                SessionErrorKind::ValidationFailed,
                format!("external_sync: {}: {}", gate.code, gate.message),
            ));
        }
    }
    Ok(Some(entry.to_owned()))
}
