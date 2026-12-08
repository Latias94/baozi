use std::path::{Path, PathBuf};

use baozi::session::{
    EditOp, QueryKind, Session, SessionControl, SessionError, SessionErrorKind, SessionReceipt,
    SessionRequest,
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
    path.canonicalize().map_err(|error| {
        SessionError::new(
            SessionErrorKind::Io,
            format!("open recipe {}: {error}", path.display()),
        )
    })
}

pub(super) fn execute(
    request: SessionRequest,
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
) -> Result<SessionReceipt, SessionError> {
    if matches!(request, SessionRequest::Query(QueryKind::Describe { .. }))
        || (control.read_only
            && !matches!(request, SessionRequest::Query(QueryKind::Summary { .. })))
    {
        return session.execute(request, control);
    }
    let (_, binding) = session.disk_recipe_state(control)?;
    let entry = roots
        .recipe_entry()
        .or_else(|| binding.as_ref().map(|binding| binding.entry.as_path()));
    if let Some(entry) = entry
        && roots.allows_disk_recipe(entry)?
    {
        return session.execute_workspace(request, entry, control);
    }
    if matches!(&request, SessionRequest::Edit(edit)
        if edit.ops.iter().any(|op| matches!(op, EditOp::WriteModule { .. })))
    {
        return Err(SessionError::new(
            SessionErrorKind::PathExcluded,
            "write_module requires an authorized disk recipe entry",
        ));
    }
    session.execute(request, control)
}

pub(super) fn refresh(
    entry: &Path,
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
) -> Result<(), SessionError> {
    if !control.read_only && roots.allows_disk_recipe(entry)? {
        session.refresh_disk_recipe(entry, control)?;
    }
    Ok(())
}
