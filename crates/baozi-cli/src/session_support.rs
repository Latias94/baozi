//! Store opening and outcome reporting shared by the session frontends.

use std::io;
use std::path::Path;

use baozi::session::{FsStore, MaterializationStatus, SessionError, SessionHead, SessionReceipt};
use serde::Serialize;

pub(crate) fn open_store(
    path: &Path,
    init: bool,
    read_only: bool,
) -> Result<FsStore, SessionError> {
    if read_only {
        return FsStore::open_read_only(path);
    }
    if init && needs_init(path)? {
        return FsStore::init(path);
    }
    FsStore::open(path)
}

pub(crate) fn needs_init(path: &Path) -> io::Result<bool> {
    match std::fs::read_dir(path) {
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
