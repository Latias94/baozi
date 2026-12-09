use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use crate::{SessionError, SessionErrorKind as Kind};

/// Canonical grant in a trusted directory tree on the host.
/// Component and identity checks reject redirects and detect replacement between checks.
/// Unix uses device and inode numbers; other platforms use a creation-time signature.
/// The host must prevent uncoordinated renames or replacements of these directories
/// during operations, since safe `std` filesystem APIs resolve paths again at use time.
pub(crate) struct NativeRoot {
    configured: PathBuf,
    canonical: PathBuf,
    identity: Metadata,
}

impl NativeRoot {
    pub(crate) fn new(path: &Path) -> Result<Self, SessionError> {
        let configured = crate::store::checked_root(path, false)?;
        let metadata = fs::symlink_metadata(&configured)?;
        if is_link(&metadata) || !metadata.is_dir() {
            return Err(excluded(path, "host root must be a directory"));
        }
        let canonical = fs::canonicalize(&configured)?;
        let identity = fs::symlink_metadata(&canonical)?;
        if !same_identity(&metadata, &identity) || is_link(&identity) {
            return Err(excluded(path, "host root changed while resolving"));
        }
        Ok(Self {
            configured,
            canonical,
            identity,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.canonical
    }

    pub(super) fn recheck(&self) -> Result<Metadata, SessionError> {
        let root = match fs::symlink_metadata(&self.canonical) {
            Ok(root) => root,
            Err(error) => {
                crate::store::checked_root(&self.canonical, false)?;
                return Err(error.into());
            }
        };
        if is_link(&root)
            || !root.is_dir()
            || !same_identity(&self.identity, &root)
            || fs::canonicalize(&self.canonical)? != self.canonical
        {
            return Err(excluded(&self.canonical, "authorized root changed"));
        }
        Ok(root)
    }

    pub(crate) fn select(&self, requested: &Path) -> Result<PathBuf, SessionError> {
        let path = std::path::absolute(requested)?;
        let relative = path
            .strip_prefix(&self.canonical)
            .or_else(|_| path.strip_prefix(&self.configured))
            .map_err(|_| excluded(requested, "outside the authorized root"))?;
        validate_components(relative)?;
        Ok(self.canonical.join(relative))
    }

    pub(crate) fn metadata(&self, path: &Path) -> Result<Option<Metadata>, SessionError> {
        Ok(self.resolve(path)?.map(|(_, metadata)| metadata))
    }

    pub(super) fn destination(
        &self,
        path: &Path,
    ) -> Result<(PathBuf, Option<Metadata>), SessionError> {
        match self.resolve(path)? {
            Some((canonical, metadata)) => Ok((canonical, Some(metadata))),
            None => Ok((canonical_destination(path)?, None)),
        }
    }

    fn resolve(&self, path: &Path) -> Result<Option<(PathBuf, Metadata)>, SessionError> {
        let relative = path
            .strip_prefix(&self.canonical)
            .map_err(|_| excluded(path, "outside the authorized root"))?;
        validate_components(relative)?;
        let mut current = self.canonical.clone();
        let mut metadata = self.recheck()?;
        for component in relative.components() {
            if !metadata.is_dir() {
                return Err(excluded(&current, "path ancestor is not a directory"));
            }
            current.push(component);
            let Some(next) = link_metadata(&current)? else {
                return Ok(None);
            };
            if is_link(&next) {
                return Err(excluded(
                    &current,
                    "symbolic links and reparse points are excluded",
                ));
            }
            metadata = next;
        }
        let canonical = fs::canonicalize(&current)?;
        if !canonical.starts_with(&self.canonical) {
            return Err(excluded(&current, "resolved outside the authorized root"));
        }
        Ok(Some((canonical, metadata)))
    }
}

pub(crate) fn validate_components(path: &Path) -> Result<(), SessionError> {
    for component in path.components() {
        match component {
            Component::Normal(name) if valid_component(name) => (),
            _ => return Err(excluded(path, "invalid relative path component")),
        }
    }
    Ok(())
}

fn valid_component(name: &OsStr) -> bool {
    if name.as_encoded_bytes().contains(&0) {
        return false;
    }
    if cfg!(windows) {
        let name = name.to_string_lossy();
        if name.ends_with(['.', ' '])
            || name.contains([':', '<', '>', '"', '|', '?', '*'])
            || name.chars().any(char::is_control)
        {
            return false;
        }
        let stem = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
        {
            return false;
        }
    }
    true
}

pub(crate) fn link_metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn is_link(metadata: &Metadata) -> bool {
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

pub(crate) fn same_identity(before: &Metadata, after: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        before.dev() == after.dev() && before.ino() == after.ino()
    }
    #[cfg(not(unix))]
    {
        before
            .created()
            .is_ok_and(|time| after.created().is_ok_and(|other| other == time))
    }
}

pub(super) fn same_version(before: &Metadata, after: &Metadata) -> bool {
    same_identity(before, after)
        && before.len() == after.len()
        && before
            .modified()
            .is_ok_and(|time| after.modified().is_ok_and(|other| other == time))
        && before.permissions() == after.permissions()
}

pub(super) fn has_multiple_links(metadata: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.is_file() && metadata.nlink() > 1
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

pub(crate) fn path_key(path: &Path) -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        return path.to_str().map_or_else(
            || path.as_os_str().to_ascii_lowercase().into(),
            |path| path.to_lowercase().into(),
        );
    }
    path.to_owned()
}

// Resolve existing components, including a dangling symlink's target, before appending missing names.
pub(crate) fn canonical_destination(path: &Path) -> io::Result<PathBuf> {
    fn resolve(path: &Path, remaining: usize) -> io::Result<PathBuf> {
        if remaining == 0 {
            return Err(io::Error::other("too many symbolic links"));
        }
        for ancestor in path.ancestors() {
            let tail = path.strip_prefix(ancestor).expect("path ancestor");
            match fs::canonicalize(ancestor) {
                Ok(resolved) => {
                    if tail.as_os_str().is_empty() {
                        return Ok(resolved);
                    }
                    return match validate_components(tail) {
                        Ok(()) => Ok(resolved.join(tail)),
                        Err(error) => Err(io::Error::new(ErrorKind::InvalidInput, error)),
                    };
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    if link_metadata(ancestor)?.as_ref().is_some_and(is_link) {
                        let parent = ancestor.parent().expect("link has a parent");
                        return resolve(
                            &parent.join(fs::read_link(ancestor)?).join(tail),
                            remaining - 1,
                        );
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            ErrorKind::NotFound,
            "filesystem root was not found",
        ))
    }
    resolve(&std::path::absolute(path)?, 40)
}

pub(crate) fn excluded(path: &Path, reason: &str) -> SessionError {
    SessionError::new(Kind::PathExcluded, format!("{}: {reason}", path.display()))
}
