//! Store opening and outcome reporting shared by the session frontends.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use baozi::session::{
    FsStore, MaterializationStatus, SessionControl, SessionError, SessionErrorKind, SessionHead,
    SessionReceipt,
};
use serde::Serialize;

pub(crate) fn open_store(
    path: &Path,
    init: bool,
    read_only: bool,
    control: &SessionControl,
) -> Result<FsStore, SessionError> {
    control.check()?;
    if !read_only && init && needs_init(path)? {
        control.check()?;
        return FsStore::init(path);
    }
    FsStore::open_with_control(path, read_only, control)
}

/// Returns the normalized absolute spelling after checking each directory component.
pub(crate) fn checked_directory(
    path: &Path,
    allow_missing_leaf: bool,
) -> Result<PathBuf, SessionError> {
    if path.as_os_str().is_empty() {
        return Err(SessionError::new(
            SessionErrorKind::PathExcluded,
            "directory path is empty",
        ));
    }
    let absolute = std::path::absolute(path).map_err(|error| excluded(path, error))?;
    let mut directory = PathBuf::new();
    let mut components = absolute.components().peekable();
    while let Some(component) = components.next() {
        match component {
            Component::Prefix(_) | Component::RootDir => directory.push(component),
            Component::CurDir => {}
            Component::ParentDir => {
                directory.pop();
            }
            Component::Normal(name) => {
                directory.push(name);
                match fs::symlink_metadata(&directory) {
                    Ok(metadata) if metadata.is_dir() && !is_reparse_redirect(&metadata) => {}
                    Ok(_) => {
                        return Err(excluded(
                            &directory,
                            "expected a directory without symlinks or reparse points",
                        ));
                    }
                    Err(error)
                        if allow_missing_leaf
                            && components.peek().is_none()
                            && error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(excluded(&directory, error)),
                }
            }
        }
    }
    Ok(directory)
}

pub(crate) fn is_reparse_redirect(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.is_symlink()
}

fn excluded(path: &Path, reason: impl std::fmt::Display) -> SessionError {
    SessionError::new(
        SessionErrorKind::PathExcluded,
        format!("{}: {reason}", path.display()),
    )
}

pub(crate) fn needs_init(path: &Path) -> io::Result<bool> {
    match fs::read_dir(path) {
        Ok(mut entries) => Ok(entries.next().transpose()?.is_none()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
    }
}

pub(crate) fn receipt_failed(receipt: &SessionReceipt) -> bool {
    receipt.rejected()
        || receipt
            .materialization
            .as_ref()
            .is_some_and(|report| report.status == MaterializationStatus::Failed)
}

pub(crate) fn error_report<'a>(
    error: &'a SessionError,
    head: Option<&'a SessionHead>,
) -> impl Serialize + 'a {
    #[derive(Serialize)]
    struct Failure<'a> {
        ok: bool,
        committed: bool,
        error_kind: &'a str,
        code: &'a str,
        message: &'a str,
        head: Option<&'a SessionHead>,
        #[serde(skip_serializing_if = "Option::is_none")]
        original_commit_seq: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        original_commit_id: Option<&'a str>,
    }
    Failure {
        ok: false,
        committed: error.original_commit_seq.is_some(),
        error_kind: error.code(),
        code: error.code(),
        message: &error.message,
        head,
        original_commit_seq: error.original_commit_seq,
        original_commit_id: error.original_commit_id.as_deref(),
    }
}
