use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};

use baozi::session::{
    AssetIngest, BaselineEditPlan, DiskRecipeBinding, DiskRecipeObservation, DiskRecipeSnapshot,
    EditOp, EditRequest, QueryKind, Session, SessionControl, SessionError, SessionErrorKind,
    SessionReceipt, SessionRequest,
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
    if matches!(request, SessionRequest::Query(QueryKind::Describe { .. })) {
        return session.execute(request, control);
    }
    let request = match request {
        SessionRequest::Edit(edit)
            if !control.read_only
                && edit
                    .ops
                    .iter()
                    .any(|op| matches!(op, EditOp::WriteModule { .. })) =>
        {
            // A rejected overlay must leave HEAD intact even when disk changes await sync.
            let (_, binding) = session.disk_recipe_state(control)?;
            let (entry, asset_root) =
                authorized_recipe(roots, binding.as_ref())?.ok_or_else(|| {
                    SessionError::new(
                        SessionErrorKind::PathExcluded,
                        "write_module requires an authorized disk recipe entry",
                    )
                })?;
            let module_control = SessionControl {
                asset_root: Some(asset_root),
                ..control.clone()
            };
            return session.execute_module_edit(edit, entry, &module_control);
        }
        request => request,
    };
    if let Some(rejected) = refresh(session, control, roots)?
        && !matches!(
            request,
            SessionRequest::History(_) | SessionRequest::Query(QueryKind::Summary { .. })
        )
    {
        return Ok(rejected);
    }
    session.execute(request, control)
}

fn authorized_recipe<'a>(
    roots: &'a AuthorizedRoots,
    binding: Option<&'a DiskRecipeBinding>,
) -> Result<Option<(&'a Path, PathBuf)>, SessionError> {
    let Some(entry) = roots
        .recipe_entry()
        .or_else(|| binding.map(|binding| binding.entry.as_path()))
    else {
        return Ok(None);
    };
    Ok(roots.disk_root(entry)?.map(|root| (entry, root)))
}

pub(super) fn refresh(
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
) -> Result<Option<SessionReceipt>, SessionError> {
    if control.read_only {
        return Ok(None);
    }
    let (head, binding) = session.disk_recipe_state(control)?;
    let Some((entry, asset_root)) = authorized_recipe(roots, binding.as_ref())? else {
        return Ok(None);
    };
    let snapshot =
        match DiskRecipeSnapshot::observe(entry, binding.as_ref(), session.budget(), control)? {
            DiskRecipeObservation::Unchanged => return Ok(None),
            DiskRecipeObservation::Invalid {
                fingerprint,
                diagnostic,
            } => {
                return Ok(Some(diagnostic.into_receipt(head, &fingerprint)));
            }
            DiskRecipeObservation::Changed(snapshot) => snapshot,
        };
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
    let receipt = session.execute_edit_with_baseline_plan(edit, &sync_control, false, |_| {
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
    Ok(None)
}
