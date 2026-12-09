use std::fs::{self, File};
use std::io;
use std::path::{self, Path, PathBuf};

use crate::io::{
    check_cancelled, check_directory_count, check_directory_path_bytes, copy_directory_paths,
};
use crate::path::has_drive_prefix;
use crate::{
    AssetHandle, AssetIo, AssetPath, AssetStream, CancellationToken, IoError, PathError,
    SharedByteBudget,
};

/// Controls how filesystem asset references are resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ExternalRefPolicy {
    /// Resolve sidecars within the configured filesystem root.
    #[default]
    SameRoot,
    /// Reject sidecar resolution and directory listing. Primary assets can still open within the root.
    Deny,
    /// Allow references to local files inside or outside the configured root.
    Unrestricted,
}

/// An asset backend for ordinary files on the host filesystem.
///
/// With `SameRoot` or `Deny`, paths are checked lexically and their canonical
/// targets must be under the canonical root. This rejects symlinks to files
/// outside the root on a stable filesystem. Canonicalization, metadata, and
/// opening are separate `std::fs` operations. Concurrent renames or link changes
/// can race these checks, so confinement assumes a stable directory tree. Supply
/// an absolute root if the process can change its working directory between reads.
/// Directory listing always stays within the root, including under `Unrestricted`.
/// It skips entries with unrepresentable names or targets that cannot be resolved
/// to a regular file or directory inside the root.
#[derive(Debug, Clone)]
pub struct FsAssetIo {
    root: PathBuf,
    policy: ExternalRefPolicy,
}

impl FsAssetIo {
    /// Creates a filesystem backend with the `SameRoot` policy. An empty root
    /// refers to the current working directory.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let mut root = root.into();
        if root.as_os_str().is_empty() {
            root.push(".");
        }
        Self {
            root,
            policy: ExternalRefPolicy::SameRoot,
        }
    }

    /// Sets the policy used when resolving references outside the primary asset's directory.
    pub fn with_policy(mut self, policy: ExternalRefPolicy) -> Self {
        self.policy = policy;
        self
    }

    fn validate_reference_origin(&self, origin: &AssetPath) -> Result<(), IoError> {
        if self.policy == ExternalRefPolicy::Deny {
            return Err(IoError::ExternalDenied);
        }
        self.validate_path(origin)
    }

    fn validate_path(&self, path: &AssetPath) -> Result<(), IoError> {
        if self.policy != ExternalRefPolicy::Unrestricted {
            return validate_confined_path(path);
        }
        if path.is_uri() {
            return Err(IoError::UnsupportedPath);
        }
        if !cfg!(windows) && has_drive_prefix(path.as_str()) {
            return Err(IoError::UnsupportedPath);
        }
        Ok(())
    }

    fn unrestricted_path(&self, path: &AssetPath) -> PathBuf {
        let path = path.as_str();
        if cfg!(windows) && (path.starts_with("//?/") || path.starts_with("//./")) {
            return PathBuf::from(path.replace('/', "\\"));
        }
        self.root.join(path)
    }
}

impl AssetIo for FsAssetIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.validate_path(path)?;
        let target = if self.policy == ExternalRefPolicy::Unrestricted {
            self.unrestricted_path(path)
        } else {
            let root = fs::canonicalize(&self.root)?;
            canonicalize_within_root(&root, root.join(path.as_str()))?
        };

        if !fs::metadata(&target)?.is_file() {
            return Err(IoError::UnsupportedPath);
        }
        let file = File::open(target)?;
        if !file.metadata()?.is_file() {
            return Err(IoError::UnsupportedPath);
        }
        Ok(AssetHandle::Stream(Box::new(file)))
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        self.validate_reference_origin(origin)?;
        let path = match origin.resolve_from_file(reference) {
            Ok(path) => path,
            Err(PathError::Escape) if self.policy == ExternalRefPolicy::Unrestricted => {
                let absolute = path::absolute(self.unrestricted_path(origin))?;
                let absolute = absolute.to_str().ok_or(IoError::UnsupportedPath)?;
                AssetPath::new(absolute)?.resolve_from_file(reference)?
            }
            Err(PathError::Escape) => return Err(IoError::OutsideRoot),
            Err(error) => return Err(error.into()),
        };
        self.validate_path(&path)?;
        Ok(path)
    }

    fn check_resolved_reference(
        &self,
        origin: &AssetPath,
        path: &AssetPath,
    ) -> Result<(), IoError> {
        self.validate_reference_origin(origin)?;
        self.validate_path(path)
    }

    fn list_dir(&self, dir: &AssetPath) -> Result<Vec<AssetPath>, IoError> {
        self.list_dir_bounded(
            dir,
            usize::MAX,
            &SharedByteBudget::new(u64::MAX),
            &CancellationToken::new(),
        )
    }

    fn list_dir_bounded(
        &self,
        dir: &AssetPath,
        max_entries: usize,
        budget: &SharedByteBudget,
        cancellation: &CancellationToken,
    ) -> Result<Vec<AssetPath>, IoError> {
        check_cancelled(cancellation)?;
        if self.policy == ExternalRefPolicy::Deny {
            return Err(IoError::ExternalDenied);
        }
        validate_confined_path(dir)?;
        let root = fs::canonicalize(&self.root)?;
        let directory = if dir.is_relative_root() {
            root.clone()
        } else {
            canonicalize_within_root(&root, root.join(dir.as_str()))?
        };
        check_cancelled(cancellation)?;

        let parent = (!dir.is_relative_root()).then_some(dir);
        let prefix_len = parent.map_or(0, |dir| dir.as_str().len() + 1);
        let mut names = Vec::new();
        let mut bytes = 0;
        for entry in fs::read_dir(directory)? {
            check_cancelled(cancellation)?;
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if matches!(name.as_str(), "" | "." | "..")
                || name.contains(['/', '\\', ':', '\0'])
                || (cfg!(windows) && invalid_windows_component(&name))
            {
                continue;
            }
            let Ok(target) = canonicalize_within_root(&root, entry.path()) else {
                continue;
            };
            let Ok(metadata) = fs::metadata(target) else {
                continue;
            };
            if metadata.is_file() || metadata.is_dir() {
                check_directory_count(names.len().saturating_add(1), max_entries)?;
                bytes = check_directory_path_bytes(budget, bytes, prefix_len + name.len())?;
                names.try_reserve(1).map_err(io::Error::other)?;
                names.push(name);
            }
        }
        copy_directory_paths(
            names.iter().map(String::as_str),
            parent,
            budget,
            bytes,
            || check_cancelled(cancellation),
        )
    }
}

impl AssetStream for File {
    fn len_hint(&self) -> Option<u64> {
        self.metadata().ok().map(|metadata| metadata.len())
    }
}

fn validate_confined_path(path: &AssetPath) -> Result<(), IoError> {
    if path.is_relative_root() {
        return Ok(());
    }
    if path.is_uri() {
        return Err(IoError::UnsupportedPath);
    }
    let path = path.as_str();
    if path.starts_with('/') || has_drive_prefix(path) {
        return Err(IoError::OutsideRoot);
    }
    if path.contains(':') || (cfg!(windows) && path.split('/').any(invalid_windows_component)) {
        return Err(IoError::UnsupportedPath);
    }
    Ok(())
}

fn canonicalize_within_root(root: &Path, path: impl AsRef<Path>) -> Result<PathBuf, IoError> {
    let target = fs::canonicalize(path)?;
    if !target.starts_with(root) {
        return Err(IoError::OutsideRoot);
    }
    Ok(target)
}

fn invalid_windows_component(component: &str) -> bool {
    if component.ends_with(['.', ' '])
        || component
            .chars()
            .any(|ch| matches!(ch, '\u{1}'..='\u{1f}' | '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return true;
    }

    let device = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    if ["CON", "PRN", "AUX", "NUL", "CLOCK$", "CONIN$", "CONOUT$"]
        .iter()
        .any(|name| device.eq_ignore_ascii_case(name))
    {
        return true;
    }
    device.split_at_checked(3).is_some_and(|(prefix, suffix)| {
        (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
            && matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_root_rejects_windows_prefixes_and_stream_names_on_any_host() {
        let io = FsAssetIo::new(".");
        let origin = AssetPath::new("models/model.gltf").unwrap();
        for reference in [
            r"C:\assets\side.bin",
            "C:side.bin",
            r"\assets\side.bin",
            r"\\server\share\side.bin",
            r"\\?\C:\assets\side.bin",
        ] {
            let path = AssetPath::new(reference).unwrap();
            assert!(matches!(
                io.resolve(&origin, reference),
                Err(IoError::OutsideRoot)
            ));
            assert!(matches!(io.open(&path), Err(IoError::OutsideRoot)));
        }

        let reference = "textures/albedo.png:stream";
        let path = AssetPath::new(reference).unwrap();
        assert!(matches!(
            io.resolve(&origin, reference),
            Err(IoError::UnsupportedPath)
        ));
        assert!(matches!(io.open(&path), Err(IoError::UnsupportedPath)));
    }
}
