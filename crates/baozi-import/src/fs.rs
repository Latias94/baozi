use std::fs::{self, File};
use std::path::{self, PathBuf};

use crate::path::has_drive_prefix;
use crate::{AssetHandle, AssetIo, AssetPath, AssetStream, IoError, PathError};

/// Controls how filesystem asset references are resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExternalRefPolicy {
    /// Resolve sidecars within the configured filesystem root.
    #[default]
    SameRoot,
    /// Reject sidecar resolution. Primary assets can still open within the root.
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

    fn validate_path(&self, path: &AssetPath) -> Result<(), IoError> {
        if path.is_uri() {
            return Err(IoError::UnsupportedPath);
        }
        let path = path.as_str();
        if self.policy == ExternalRefPolicy::Unrestricted {
            if !cfg!(windows) && has_drive_prefix(path) {
                return Err(IoError::UnsupportedPath);
            }
        } else {
            if path.starts_with('/') || has_drive_prefix(path) {
                return Err(IoError::OutsideRoot);
            }
            if path.contains(':')
                || (cfg!(windows) && path.split('/').any(invalid_windows_component))
            {
                return Err(IoError::UnsupportedPath);
            }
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
            let target = fs::canonicalize(root.join(path.as_str()))?;
            if !target.starts_with(&root) {
                return Err(IoError::OutsideRoot);
            }
            target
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
        if self.policy == ExternalRefPolicy::Deny {
            return Err(IoError::ExternalDenied);
        }
        self.validate_path(origin)?;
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
}

impl AssetStream for File {
    fn len_hint(&self) -> Option<u64> {
        self.metadata().ok().map(|metadata| metadata.len())
    }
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
