//! Run a dry run against an isolated copy of a consistent native session.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use baozi::session::{FsStore, SessionControl, SessionError, SessionErrorKind, SessionHead};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::session_support::needs_init;

use super::{CliResult, Reply, encode};

pub(super) fn open(
    root: &Path,
    init: bool,
    control: &SessionControl,
) -> Result<(FsStore, TempDir), SessionError> {
    let temporary = tempfile::Builder::new()
        .prefix("baozi-dry-run-")
        .tempdir()?;
    if init && needs_init(root)? {
        return Ok((FsStore::init(temporary.path())?, temporary));
    }
    let source = FsStore::open_read_only(root)?;
    copy_snapshot(source.root(), temporary.path(), control)?;
    Ok((FsStore::open(temporary.path())?, temporary))
}

fn copy_snapshot(
    root: &Path,
    destination: &Path,
    control: &SessionControl,
) -> Result<(), SessionError> {
    // A filesystem snapshot must exclude partially installed objects from concurrent
    // writers. Only the temporary session is opened for execution or publication.
    let _maintenance = lock(root, "MAINT.lock", true, control)?;
    {
        let _commit = lock(root, "COMMIT.lock", false, control)?;
        for name in ["HEAD", "FORMAT"] {
            copy_regular(&root.join(name), &destination.join(name))?;
        }
    }
    for name in ["COMMIT.lock", "MAINT.lock"] {
        File::create_new(destination.join(name))?;
    }
    for name in ["objects", "tmp", "pins"] {
        fs::create_dir(destination.join(name))?;
    }
    for bucket in fs::read_dir(root.join("objects"))? {
        control.check()?;
        let bucket = bucket?;
        let name = bucket.file_name();
        if !bucket.file_type()?.is_dir()
            || !name.to_str().is_some_and(|prefix| valid_hex(prefix, 2))
        {
            return Err(corrupted("invalid session object bucket"));
        }
        let target = destination.join("objects").join(&name);
        fs::create_dir(&target)?;
        for entry in fs::read_dir(bucket.path())? {
            control.check()?;
            let entry = entry?;
            let id = entry.file_name();
            if !id.to_str().is_some_and(|id| {
                valid_hex(id, 64) && id.starts_with(name.to_str().expect("validated prefix"))
            }) {
                return Err(corrupted("invalid session object filename"));
            }
            copy_regular(&entry.path(), &target.join(id))?;
        }
    }
    Ok(())
}

fn valid_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn copy_regular(source: &Path, destination: &Path) -> Result<(), SessionError> {
    if !fs::symlink_metadata(source)?.is_file() {
        return Err(corrupted("session snapshot requires regular files"));
    }
    fs::copy(source, destination)?;
    Ok(())
}

fn lock(
    root: &Path,
    name: &str,
    exclusive: bool,
    control: &SessionControl,
) -> Result<File, SessionError> {
    let path = root.join(name);
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(corrupted("session snapshot requires regular lock files"));
    }
    let file = OpenOptions::new().read(true).write(exclusive).open(&path)?;
    let started = Instant::now();
    let mut backoff = Duration::from_millis(2);
    loop {
        control.check()?;
        match if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        } {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(error)) => return Err(error.into()),
            Err(TryLockError::WouldBlock) => (),
        }
        let remaining = control.lock_timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err(SessionError::new(
                SessionErrorKind::LockTimeout,
                format!("timed out acquiring {name}"),
            ));
        }
        std::thread::sleep(remaining.min(backoff));
        backoff = (backoff * 2).min(Duration::from_millis(50));
    }
}

fn corrupted(message: &str) -> SessionError {
    SessionError::new(SessionErrorKind::StoreCorrupted, message)
}

pub(super) fn report(mut reply: Reply, head: SessionHead) -> CliResult {
    let artifacts = reply.value["artifacts"].take();
    reply.value["artifacts"] = json!([]);
    reply.value["data"]["planned_artifacts"] = json!(artifacts.as_array().into_iter().flatten().map(|artifact| {
        json!({"filename": artifact["filename"], "role": artifact["role"], "byte_len": artifact["byte_len"], "sha256": artifact["sha256"]})
    }).collect::<Vec<Value>>());
    reply.value["head"] = encode(head)?;
    reply.value["committed"] = json!(false);
    reply.value["dry_run"] = json!(true);
    Ok(reply)
}
