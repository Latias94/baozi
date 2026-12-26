use crate::store::wait_for_lock;
use std::fs::{File, Metadata, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::Path;

use crate::{SessionControl, SessionError};

use super::super::paths::{
    DirectoryIdentity, NativeRoot, excluded, has_multiple_links, same_identity,
};
use super::{Guard, conflict};

pub(super) const DIRECTORY_LOCK: &str = ".baozi-materialize.lock";
const SESSION_LOCK_MARKER: &[u8] = b"baozi-session-materialize-lock\n";
#[cfg(not(unix))]
const DIRECTORY_LOCK_MARKER: &[u8] = b"baozi-directory-materialize-lock\n";

pub(super) fn acquire_lock(session: &Path, control: &SessionControl) -> Result<File, SessionError> {
    let root = NativeRoot::new(session)?;
    lock_regular_file(
        &root,
        &root.path().join("MATERIALIZE.lock"),
        SESSION_LOCK_MARKER,
        control,
    )
}

pub(super) fn lock_directory(
    guard: &Guard,
    path: &Path,
    control: &SessionControl,
) -> Result<File, SessionError> {
    let before = guard
        .inspect(path)?
        .filter(Metadata::is_dir)
        .ok_or_else(|| conflict(path, "destination directory changed"))?;
    let identity = DirectoryIdentity::capture(path, &before)?;
    #[cfg(unix)]
    let file = {
        let dir = File::open(path)?;
        if !identity.matches(path, &dir.metadata()?)? {
            return Err(conflict(
                path,
                "destination directory changed while opening it",
            ));
        }
        wait(&dir, path, control)?;
        dir
    };
    #[cfg(not(unix))]
    let file = {
        let lock = path.join(DIRECTORY_LOCK);
        guard.inspect(&lock)?;
        lock_regular_file(&guard.root, &lock, DIRECTORY_LOCK_MARKER, control)?
    };
    if !guard
        .inspect(path)?
        .is_some_and(|after| identity.matches(path, &after).unwrap_or(false))
    {
        return Err(conflict(
            path,
            "destination directory changed while acquiring its lock",
        ));
    }
    Ok(file)
}

fn lock_regular_file(
    root: &NativeRoot,
    path: &Path,
    marker: &[u8],
    control: &SessionControl,
) -> Result<File, SessionError> {
    let inspect = || {
        root.metadata(path)?
            .filter(|metadata| metadata.is_file() && !has_multiple_links(metadata))
            .ok_or_else(|| excluded(path, "materialization lock must be a regular file"))
    };
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    let file = match options.clone().create_new(true).open(path) {
        Ok(mut file) => {
            file.write_all(marker)?;
            file
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            inspect()?;
            options.open(path)?
        }
        Err(error) => return Err(error.into()),
    };
    let opened = file.metadata()?;
    if !same_identity(&opened, &inspect()?) {
        return Err(conflict(
            path,
            "materialization lock changed while opening it",
        ));
    }
    wait(&file, path, control)?;
    if !same_identity(&opened, &inspect()?) {
        return Err(conflict(
            path,
            "materialization lock changed while acquiring it",
        ));
    }
    Ok(file)
}

fn wait(file: &File, path: &Path, control: &SessionControl) -> Result<(), SessionError> {
    wait_for_lock(
        &format!("materialization lock for {}", path.display()),
        control,
        || match file.try_lock() {
            Ok(()) => Ok(Some(())),
            Err(TryLockError::Error(error)) => Err(error.into()),
            Err(TryLockError::WouldBlock) => Ok(None),
        },
    )
}

#[test]
fn busy_materialization_lock_respects_deadline_and_cancellation() {
    let temp = tempfile::NamedTempFile::new().unwrap();
    let lock = temp.reopen().unwrap();
    lock.lock().unwrap();
    let control = SessionControl {
        lock_timeout: std::time::Duration::from_millis(1),
        ..Default::default()
    };
    let attempt = || {
        wait(temp.as_file(), temp.path(), &control)
            .unwrap_err()
            .kind
    };
    assert_eq!(attempt(), crate::SessionErrorKind::LockTimeout);
    control.cancellation.cancel();
    assert_eq!(attempt(), crate::SessionErrorKind::Cancelled);
}
