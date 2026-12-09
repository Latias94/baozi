use std::collections::BTreeSet;
#[cfg(not(unix))]
use std::fs;
use std::fs::Metadata;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use baozi_core::SharedBytes;

use crate::store::Maintenance;
use crate::{SessionArtifactRef, SessionControl, SessionError, SessionErrorKind as Kind};

#[cfg(unix)]
use super::paths::same_identity;
use super::paths::{
    NativeRoot, canonical_destination, excluded, has_multiple_links, link_metadata, path_key,
    same_version, validate_components,
};
use super::protection::{InputProtection, ProtectedInput};
use super::{DeliveryScope, MaterializationReport, MaterializeSpec};

mod locks;
mod publish;

use locks::acquire_lock;
#[cfg(test)]
use std::time::Duration;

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
    let mut inputs = InputProtection::default();
    inputs.add_paths(input_paths, control)?;
    observe_generated(
        &DeliveryScope {
            session_dir,
            inputs: &inputs,
            control,
        },
        spec,
        files,
    )?;
    Ok(())
}

/// Stages and publishes an artifact bundle beneath the host's authorized export root.
///
/// Baozi writers sharing a destination directory serialize publication and rollback.
/// The host must keep the export directory and its ancestors under trusted control.
/// Delivery failures after preflight return a report with per-file outcomes.
pub fn materialize(
    session_dir: Option<&Path>,
    spec: &MaterializeSpec,
    files: &[(String, SharedBytes)],
    input_paths: &[PathBuf],
    commit_seq: u64,
    control: &SessionControl,
) -> Result<MaterializationReport, SessionError> {
    let mut inputs = InputProtection::default();
    inputs.add_paths(input_paths, control)?;
    let scope = DeliveryScope {
        session_dir,
        inputs: &inputs,
        control,
    };
    let _lock = lock_session(&scope)?;
    let plan = plan_files(&scope, spec, generated_files(files))?;
    Ok(publish::publish_checked(&plan, commit_seq, control, || {
        Ok(())
    }))
}

pub(crate) struct ObservedTargets {
    root: NativeRoot,
    files: Vec<(PathBuf, Option<Metadata>)>,
}

pub(crate) fn observe_generated(
    scope: &DeliveryScope<'_>,
    spec: &MaterializeSpec,
    files: &[(String, SharedBytes)],
) -> Result<ObservedTargets, SessionError> {
    let plan = plan_files(scope, spec, generated_files(files))?;
    Ok(ObservedTargets {
        root: plan.guard.root,
        files: plan
            .targets
            .into_iter()
            .map(|target| (target.path, target.before))
            .collect(),
    })
}

pub(crate) fn deliver_generated(
    scope: &DeliveryScope<'_>,
    spec: &MaterializeSpec,
    files: &[(String, SharedBytes)],
    observed: &ObservedTargets,
    commit_seq: u64,
    confirm_head: impl FnOnce() -> Result<(), SessionError>,
) -> Result<MaterializationReport, SessionError> {
    let _lock = lock_session(scope)?;
    let plan = plan_files(scope, spec, generated_files(files))?;
    observed.root.recheck()?;
    if observed.root.path() != plan.guard.root.path() || observed.files.len() != plan.targets.len()
    {
        return Err(conflict(
            plan.guard.root.path(),
            "output plan changed after preflight",
        ));
    }
    for (target, (path, before)) in plan.targets.iter().zip(&observed.files) {
        let unchanged = match (before, &target.before) {
            (None, None) => true,
            (Some(before), Some(after)) => same_version(before, after),
            _ => false,
        };
        if !unchanged || target.path != *path {
            return Err(conflict(path, "destination changed after preflight"));
        }
    }
    Ok(publish::publish_checked(
        &plan,
        commit_seq,
        scope.control,
        confirm_head,
    ))
}

pub(crate) fn deliver_checkout(
    scope: &DeliveryScope<'_>,
    spec: &MaterializeSpec,
    files: &[(String, SharedBytes)],
    commit_seq: u64,
) -> Result<MaterializationReport, SessionError> {
    let _lock = lock_session(scope)?;
    let plan = plan_files(scope, spec, generated_files(files))?;
    Ok(publish::publish_checked(
        &plan,
        commit_seq,
        scope.control,
        || Ok(()),
    ))
}

pub(crate) fn deliver_retained(
    scope: &DeliveryScope<'_>,
    spec: &MaterializeSpec,
    artifacts: &[SessionArtifactRef],
    store: &Maintenance<'_>,
    commit_seq: u64,
    dry_run: bool,
) -> Result<Option<MaterializationReport>, SessionError> {
    let _lock = if dry_run { None } else { lock_session(scope)? };
    let files = artifacts.iter().map(|artifact| {
        (
            artifact.filename.as_str(),
            Payload::Retained(store, artifact),
        )
    });
    let plan = plan_files(scope, spec, files)?;
    if dry_run {
        for target in &plan.targets {
            target.payload.copy_to(&mut io::sink(), scope.control)?;
        }
        return Ok(None);
    }
    Ok(Some(publish::publish_checked(
        &plan,
        commit_seq,
        scope.control,
        || Ok(()),
    )))
}

fn lock_session(scope: &DeliveryScope<'_>) -> Result<Option<std::fs::File>, SessionError> {
    if scope.control.read_only {
        return Err(SessionError::new(
            Kind::ReadOnly,
            "materialization requires a writable session",
        ));
    }
    export_root(scope.control)?;
    scope
        .session_dir
        .map(|dir| acquire_lock(dir, scope.control))
        .transpose()
}

fn export_root(control: &SessionControl) -> Result<&Path, SessionError> {
    control.check()?;
    control
        .export_root
        .as_deref()
        .ok_or_else(|| SessionError::new(Kind::PathExcluded, "host has no authorized export root"))
}

fn generated_files(files: &[(String, SharedBytes)]) -> impl Iterator<Item = (&str, Payload<'_>)> {
    files
        .iter()
        .map(|(name, bytes)| (name.as_str(), Payload::Generated(bytes)))
}

#[cfg(test)]
fn plan<'a>(
    session_dir: Option<&Path>,
    spec: &MaterializeSpec,
    files: &'a [(String, SharedBytes)],
    input_paths: &[PathBuf],
    control: &SessionControl,
) -> Result<Plan<'a>, SessionError> {
    let mut inputs = InputProtection::default();
    inputs.add_paths(input_paths, control)?;
    plan_files(
        &DeliveryScope {
            session_dir,
            inputs: &inputs,
            control,
        },
        spec,
        generated_files(files),
    )
}

fn plan_files<'a>(
    scope: &DeliveryScope<'_>,
    spec: &MaterializeSpec,
    files: impl Iterator<Item = (&'a str, Payload<'a>)>,
) -> Result<Plan<'a>, SessionError> {
    let control = scope.control;
    let guard = Guard::new(scope)?;
    let output_dir = guard.root.select(&spec.output_dir)?;
    if guard
        .inspect(&output_dir)?
        .is_some_and(|metadata| !metadata.is_dir())
    {
        return Err(conflict(&output_dir, "output directory is not a directory"));
    }
    let mut names = BTreeSet::new();
    let mut overrides: BTreeSet<_> = spec.target_filenames.keys().map(String::as_str).collect();
    let mut targets = Vec::new();
    for (name, payload) in files {
        control.check()?;
        // First check the requested spelling so a link cannot disappear into its canonical path.
        let mapped = spec.target_filenames.get(name);
        overrides.remove(name);
        let filename = mapped.map_or(name, String::as_str);
        let requested = output_dir.join(artifact_path(filename)?);
        let (path, mut before) = guard.inspect_destination(&requested)?;
        if path != requested {
            before = guard.inspect(&path)?;
        }
        if !names.insert(path_key(&path)) {
            return Err(conflict(&path, "multiple artifacts name this destination"));
        }
        let mut matched = false;
        if let Some(metadata) = &before {
            if !metadata.is_file() {
                return Err(conflict(&path, "destination is not a regular file"));
            }
            matched =
                publish::matches_payload(&guard, &path, metadata, &payload, || control.check())?;
            if !matched && guard.legacy_unknown {
                return Err(conflict(
                    &path,
                    "original input paths are unknown for a legacy artifact or revision",
                ));
            }
            if !matched && !spec.overwrite {
                return Err(conflict(
                    &path,
                    "destination differs and overwrite is disabled",
                ));
            }
        }
        targets.push(Target {
            name: filename.to_owned(),
            requested,
            path,
            payload,
            before,
            matched,
        });
    }
    if !overrides.is_empty() {
        return Err(crate::error::invalid(
            "target_filenames names an unknown artifact",
        ));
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
    if name.contains('\\')
        || name.split('/').any(|part| {
            matches!(part, "" | "." | "..") || part.eq_ignore_ascii_case(locks::DIRECTORY_LOCK)
        })
    {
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
    name: String,
    requested: PathBuf,
    path: PathBuf,
    payload: Payload<'a>,
    before: Option<Metadata>,
    matched: bool,
}

impl Target<'_> {
    fn inspect_current(&self, guard: &Guard) -> Result<Option<Metadata>, SessionError> {
        let (canonical, metadata) = guard.inspect_destination(&self.requested)?;
        if canonical != self.path {
            return Err(conflict(
                &self.requested,
                "destination alias changed after preflight",
            ));
        }
        if canonical != self.requested {
            return guard.inspect(&canonical);
        }
        Ok(metadata)
    }

    fn recheck(&self, guard: &Guard) -> Result<(), SessionError> {
        match (&self.before, self.inspect_current(guard)?) {
            (None, None) => Ok(()),
            (Some(before), Some(after)) if same_version(before, &after) => Ok(()),
            _ => Err(conflict(&self.path, "destination changed after preflight")),
        }
    }
}

enum Payload<'a> {
    Generated(&'a SharedBytes),
    Retained(&'a Maintenance<'a>, &'a SessionArtifactRef),
}

impl Payload<'_> {
    fn len(&self) -> u64 {
        match self {
            Self::Generated(bytes) => bytes.len() as u64,
            Self::Retained(_, artifact) => artifact.byte_len,
        }
    }

    fn copy_to(
        &self,
        destination: &mut dyn Write,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        match self {
            Self::Generated(bytes) => {
                for block in bytes.chunks(64 * 1024) {
                    control.check()?;
                    destination.write_all(block)?;
                }
                Ok(())
            }
            Self::Retained(store, artifact) => store.copy_artifact(
                &artifact.object_id,
                artifact.byte_len,
                &artifact.sha256,
                destination,
                control,
            ),
        }
    }
}

struct Guard {
    root: NativeRoot,
    session: Option<PathBuf>,
    inputs: Vec<(PathBuf, ProtectedInput)>,
    legacy_unknown: bool,
}

impl Guard {
    fn new(scope: &DeliveryScope<'_>) -> Result<Self, SessionError> {
        let control = scope.control;
        let root = NativeRoot::new(export_root(control)?)?;
        let session = scope.session_dir.map(canonical_destination).transpose()?;
        let mut protection = scope.inputs.clone();
        protection.add_paths(&control.input_paths, control)?;
        let mut legacy_unknown = protection.legacy_unknown;
        let inputs = protection
            .inputs()
            .filter_map(|input| match input.path() {
                Some(path) => Some((path_key(&path), input.clone())),
                None => {
                    legacy_unknown = true;
                    None
                }
            })
            .collect();
        Ok(Self {
            root,
            session,
            inputs,
            legacy_unknown,
        })
    }

    fn inspect(&self, path: &Path) -> Result<Option<Metadata>, SessionError> {
        Ok(self.inspect_destination(path)?.1)
    }

    fn inspect_destination(
        &self,
        path: &Path,
    ) -> Result<(PathBuf, Option<Metadata>), SessionError> {
        let (canonical, metadata) = self.root.destination(path)?;
        if let Some(session) = &self.session {
            protect_session(session, &canonical, metadata.as_ref())?;
        }
        if metadata.as_ref().is_some_and(has_multiple_links) {
            return Err(excluded(path, "destination has multiple hard links"));
        }
        let key = path_key(&canonical);
        for (input, record) in &self.inputs {
            if key.starts_with(input) || metadata.as_ref().is_some_and(|dest| record.aliases(dest))
            {
                return Err(excluded(path, "destination aliases a protected input"));
            }
        }
        Ok((canonical, metadata))
    }

    pub(super) fn aliases_protected_input(&self, metadata: &Metadata) -> bool {
        self.inputs
            .iter()
            .any(|(_, record)| record.aliases(metadata))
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
    // Unix directory identity uses (dev, ino) and catches bind mounts. Windows forbids
    // directory hard links, canonical_destination already resolves junctions/subst/short
    // paths, and NTFS created() timestamps collide for sibling directories created in
    // the same system clock tick.
    #[cfg(unix)]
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
        && session_file_may_alias(session, destination, metadata)?
    {
        return Err(excluded(
            destination,
            "destination may hard-link a session file",
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn session_file_may_alias(
    session: &Path,
    destination_path: &Path,
    destination: &Metadata,
) -> Result<bool, SessionError> {
    // Stable std does not expose Windows file indices or hard-link counts. A matching
    // metadata signature in the protected tree is sufficient to exclude a destination,
    // except when small readable files prove distinct contents.
    if !link_metadata(session)?.is_some_and(|metadata| metadata.is_dir()) {
        return Ok(false);
    }
    let mut pending = vec![session.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if super::paths::is_link(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() && same_version(destination, &metadata) {
                if destination.len() > 0 && destination.len() <= 4096 {
                    let Ok(dest_bytes) = fs::read(destination_path) else {
                        return Ok(true);
                    };
                    let Ok(entry_bytes) = fs::read(entry.path()) else {
                        return Ok(true);
                    };
                    if dest_bytes != entry_bytes {
                        continue;
                    }
                }
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn conflict(path: &Path, reason: &str) -> SessionError {
    SessionError::new(
        Kind::MaterializationConflict,
        format!("{}: {reason}", path.display()),
    )
}

#[cfg(test)]
mod tests;
