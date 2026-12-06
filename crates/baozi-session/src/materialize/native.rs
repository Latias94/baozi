use std::collections::BTreeSet;
#[cfg(not(unix))]
use std::fs;
use std::fs::{File, Metadata, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use baozi_core::SharedBytes;

use crate::{SessionControl, SessionError, SessionErrorKind as Kind};

use super::paths::{
    NativeRoot, canonical_destination, excluded, has_multiple_links, is_link, link_metadata,
    path_key, same_identity, same_version, validate_components,
};
use super::{MaterializationReport, MaterializeSpec};

mod publish;

/// Rejects a native destination inside the session directory or aliasing its files.
pub fn exclude_session_path(session_dir: &Path, destination: &Path) -> Result<(), SessionError> {
    let session = canonical_destination(session_dir)?;
    let requested = std::path::absolute(destination)?;
    let session_key = path_key(&session);
    // A link pointing out of the session must still be excluded at its original location.
    if requested
        .ancestors()
        .any(|path| path_key(path).starts_with(&session_key))
    {
        return Err(excluded(
            destination,
            "destination is inside the session directory",
        ));
    }
    let path = canonical_destination(&requested)?;
    for ancestor in requested.ancestors().skip(1) {
        if path_key(&canonical_destination(ancestor)?).starts_with(&session_key) {
            return Err(excluded(
                destination,
                "destination traverses the session directory",
            ));
        }
    }
    protect_session(&session, &path, link_metadata(&path)?.as_ref())
}

/// Checks every output and protected input before any destination is changed.
/// Native delivery requires an authorized [`SessionControl::export_root`].
pub fn preflight_materialization(
    session_dir: Option<&Path>,
    spec: &MaterializeSpec,
    files: &[(String, SharedBytes)],
    input_paths: &[PathBuf],
    control: &SessionControl,
) -> Result<(), SessionError> {
    let _ = plan(session_dir, spec, files, input_paths, control)?;
    Ok(())
}

/// Stages and publishes an artifact bundle beneath the host's authorized export root.
///
/// Calls for the same native session serialize on its `MATERIALIZE.lock`. If publishing
/// fails, destinations are restored only while they still hold this attempt's files.
/// Delivery failures after preflight return a report with per-file outcomes.
pub fn materialize(
    session_dir: Option<&Path>,
    spec: &MaterializeSpec,
    files: &[(String, SharedBytes)],
    input_paths: &[PathBuf],
    commit_seq: u64,
    control: &SessionControl,
) -> Result<MaterializationReport, SessionError> {
    export_root(control)?;
    let _lock = session_dir
        .map(|dir| acquire_lock(dir, control))
        .transpose()?;
    let plan = plan(session_dir, spec, files, input_paths, control)?;
    Ok(publish::publish(&plan, commit_seq, control))
}

fn export_root(control: &SessionControl) -> Result<&Path, SessionError> {
    control.check()?;
    if control.read_only {
        return Err(SessionError::new(
            Kind::ReadOnly,
            "materialization requires a writable session",
        ));
    }
    control
        .export_root
        .as_deref()
        .ok_or_else(|| SessionError::new(Kind::PathExcluded, "host has no authorized export root"))
}

fn plan<'a>(
    session_dir: Option<&Path>,
    spec: &MaterializeSpec,
    files: &'a [(String, SharedBytes)],
    input_paths: &[PathBuf],
    control: &SessionControl,
) -> Result<Plan<'a>, SessionError> {
    let guard = Guard::new(export_root(control)?, session_dir, input_paths, control)?;
    let output_dir = guard.root.select(&spec.output_dir)?;
    if guard
        .inspect(&output_dir)?
        .is_some_and(|metadata| !metadata.is_dir())
    {
        return Err(conflict(&output_dir, "output directory is not a directory"));
    }
    let mut names = BTreeSet::new();
    let mut targets = Vec::with_capacity(files.len());
    for (name, bytes) in files {
        control.check()?;
        // First check the requested spelling so a link cannot disappear into its canonical path.
        let requested = output_dir.join(artifact_path(name)?);
        guard.inspect(&requested)?;
        let path = canonical_destination(&requested)?;
        let before = guard.inspect(&path)?;
        if !names.insert(path_key(&path)) {
            return Err(conflict(&path, "multiple artifacts name this destination"));
        }
        let mut matched = false;
        if let Some(metadata) = &before {
            if !metadata.is_file() {
                return Err(conflict(&path, "destination is not a regular file"));
            }
            matched = publish::matches_bytes(&guard, &path, metadata, bytes, || control.check())?;
            if !matched && !spec.overwrite {
                return Err(conflict(
                    &path,
                    "destination differs and overwrite is disabled",
                ));
            }
        }
        targets.push(Target {
            name,
            requested,
            path,
            bytes,
            before,
            matched,
        });
    }
    for path in &names {
        if path
            .ancestors()
            .skip(1)
            .any(|parent| names.contains(parent))
        {
            return Err(conflict(
                path,
                "an artifact is an ancestor of another destination",
            ));
        }
    }
    Ok(Plan {
        guard,
        targets,
        names,
    })
}

fn artifact_path(name: &str) -> Result<&Path, SessionError> {
    let path = Path::new(name);
    if name.contains('\\') || name.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err(excluded(path, "artifact name must be a relative file path"));
    }
    validate_components(path)?;
    Ok(path)
}

struct Plan<'a> {
    guard: Guard,
    targets: Vec<Target<'a>>,
    names: BTreeSet<PathBuf>,
}

struct Target<'a> {
    name: &'a str,
    requested: PathBuf,
    path: PathBuf,
    bytes: &'a SharedBytes,
    before: Option<Metadata>,
    matched: bool,
}

impl Target<'_> {
    fn recheck(&self, guard: &Guard) -> Result<(), SessionError> {
        guard.inspect(&self.requested)?;
        if canonical_destination(&self.requested)? != self.path {
            return Err(conflict(
                &self.requested,
                "destination alias changed after preflight",
            ));
        }
        match (&self.before, guard.inspect(&self.path)?) {
            (None, None) => Ok(()),
            (Some(before), Some(after)) if same_version(before, &after) => Ok(()),
            _ => Err(conflict(&self.path, "destination changed after preflight")),
        }
    }
}

struct Guard {
    root: NativeRoot,
    session: Option<PathBuf>,
    inputs: Vec<(PathBuf, Option<Metadata>)>,
}

impl Guard {
    fn new(
        root: &Path,
        session_dir: Option<&Path>,
        input_paths: &[PathBuf],
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        let root = NativeRoot::new(root)?;
        let session = session_dir.map(canonical_destination).transpose()?;
        let mut inputs = Vec::new();
        for input in input_paths.iter().chain(&control.input_paths) {
            control.check()?;
            let path = canonical_destination(input)?;
            inputs.push((path_key(&path), link_metadata(&path)?));
        }
        Ok(Self {
            root,
            session,
            inputs,
        })
    }

    fn inspect(&self, path: &Path) -> Result<Option<Metadata>, SessionError> {
        let metadata = self.root.metadata(path)?;
        let canonical = canonical_destination(path)?;
        if let Some(session) = &self.session {
            protect_session(session, &canonical, metadata.as_ref())?;
        }
        if metadata.as_ref().is_some_and(has_multiple_links) {
            return Err(excluded(path, "destination has multiple hard links"));
        }
        let key = path_key(&canonical);
        for (input, identity) in &self.inputs {
            if key.starts_with(input)
                || metadata
                    .as_ref()
                    .zip(identity.as_ref())
                    .is_some_and(|(dest, source)| aliases(dest, source))
            {
                return Err(excluded(path, "destination aliases a protected input"));
            }
        }
        Ok(metadata)
    }
}

fn aliases(left: &Metadata, right: &Metadata) -> bool {
    #[cfg(unix)]
    {
        same_identity(left, right)
    }
    #[cfg(not(unix))]
    {
        same_version(left, right)
    }
}

fn protect_session(
    session: &Path,
    destination: &Path,
    metadata: Option<&Metadata>,
) -> Result<(), SessionError> {
    if path_key(destination).starts_with(path_key(session)) {
        return Err(excluded(
            destination,
            "destination is inside the session directory",
        ));
    }
    if metadata.is_some_and(has_multiple_links) {
        return Err(excluded(destination, "destination has multiple hard links"));
    }
    if let Some(identity) = link_metadata(session)?.filter(Metadata::is_dir) {
        for ancestor in destination.ancestors() {
            if link_metadata(ancestor)?
                .is_some_and(|other| other.is_dir() && same_identity(&identity, &other))
            {
                return Err(excluded(
                    destination,
                    "destination aliases the session directory",
                ));
            }
        }
    }
    #[cfg(not(unix))]
    if let Some(metadata) = metadata.filter(|metadata| metadata.is_file())
        && session_file_may_alias(session, metadata)?
    {
        return Err(excluded(
            destination,
            "destination may hard-link a session file",
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn session_file_may_alias(session: &Path, destination: &Metadata) -> Result<bool, SessionError> {
    // Stable std does not expose Windows file indices or hard-link counts. A matching
    // metadata signature in the protected tree is sufficient to exclude a destination.
    if !link_metadata(session)?.is_some_and(|metadata| metadata.is_dir()) {
        return Ok(false);
    }
    let mut pending = vec![session.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if is_link(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() && aliases(destination, &metadata) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn acquire_lock(session: &Path, control: &SessionControl) -> Result<File, SessionError> {
    let root = NativeRoot::new(session)?;
    let path = root.path().join("MATERIALIZE.lock");
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    let file = match options.clone().create_new(true).open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            check_lock_file(&root, &path)?;
            options.open(&path)?
        }
        Err(error) => return Err(error.into()),
    };
    let opened = file.metadata()?;
    if !same_identity(&opened, &check_lock_file(&root, &path)?) {
        return Err(conflict(
            &path,
            "materialization lock changed while opening it",
        ));
    }
    let start = Instant::now();
    let mut delay = Duration::from_millis(2);
    loop {
        control.check()?;
        match file.try_lock() {
            Ok(()) => {
                if !same_identity(&opened, &check_lock_file(&root, &path)?) {
                    return Err(conflict(
                        &path,
                        "materialization lock changed while acquiring it",
                    ));
                }
                return Ok(file);
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
            Err(TryLockError::WouldBlock) => {
                let left = control.lock_timeout.saturating_sub(start.elapsed());
                if left.is_zero() {
                    return Err(SessionError::new(
                        Kind::LockTimeout,
                        "timed out acquiring MATERIALIZE.lock",
                    ));
                }
                std::thread::sleep(delay.min(left));
                delay = (delay * 2).min(Duration::from_millis(50));
            }
        }
    }
}

fn check_lock_file(root: &NativeRoot, path: &Path) -> Result<Metadata, SessionError> {
    root.metadata(path)?
        .filter(|metadata| {
            metadata.is_file() && !is_link(metadata) && !has_multiple_links(metadata)
        })
        .ok_or_else(|| excluded(path, "materialization lock must be a regular file"))
}

fn conflict(path: &Path, reason: &str) -> SessionError {
    SessionError::new(
        Kind::MaterializationConflict,
        format!("{}: {reason}", path.display()),
    )
}

#[cfg(test)]
mod tests;
