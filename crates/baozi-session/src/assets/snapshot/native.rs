use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use baozi_core::{CancellationToken, SharedBytes};
use baozi_import::{AssetPath, IoError};

use crate::materialize::paths::{NativeRoot, excluded, same_identity};
use crate::{SessionControl, SessionError, SessionErrorKind as Kind};

use super::AssetName;

pub(super) struct NativeSource {
    grant: NativeRoot,
    root: PathBuf,
    prefix: Option<String>,
}

impl NativeSource {
    pub(super) fn new(
        requested: Option<&Path>,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        let authorized = control.asset_root.as_deref().ok_or_else(|| {
            SessionError::new(Kind::PathExcluded, "host has no authorized asset root")
        })?;
        let grant = NativeRoot::new(authorized)?;
        let root = match requested {
            Some(path) => grant.select(path)?,
            None => grant.path().to_owned(),
        };
        if !grant
            .metadata(&root)?
            .is_some_and(|metadata| metadata.is_dir())
        {
            return Err(excluded(&root, "asset root must be an existing directory"));
        }
        let relative = root
            .strip_prefix(grant.path())
            .expect("authorized asset root");
        let mut components = Vec::new();
        for component in relative.components() {
            let name = component
                .as_os_str()
                .to_str()
                .filter(|name| !name.contains('\\'))
                .ok_or_else(|| {
                    excluded(
                        &root,
                        "native subdirectory cannot be represented as an asset path",
                    )
                })?;
            components.push(name);
        }
        let prefix = if components.is_empty() {
            None
        } else {
            let prefix = components.join("/");
            AssetName::parse(&prefix)?;
            Some(prefix)
        };
        Ok(Self {
            grant,
            root,
            prefix,
        })
    }

    pub(super) fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }

    pub(super) fn path(&self, path: &AssetPath) -> PathBuf {
        self.root.join(path.as_str())
    }

    pub(super) fn snapshot(
        &self,
        path: &AssetPath,
        limit: usize,
        cancellation: &CancellationToken,
    ) -> Result<Option<SharedBytes>, IoError> {
        let path = self.path(path);
        let Some(before) = self.grant.metadata(&path).map_err(path_error)? else {
            return Ok(None);
        };
        if !before.is_file() {
            return Err(IoError::UnsupportedPath);
        }
        let file = File::open(&path)?;
        let opened = file.metadata()?;
        let after = self.grant.metadata(&path).map_err(path_error)?;
        if !opened.is_file()
            || !same_identity(&before, &opened)
            || !after.is_some_and(|metadata| same_identity(&metadata, &opened))
        {
            return Err(IoError::OutsideRoot);
        }
        let length = opened.len();
        let check_length = |actual| {
            if actual > limit as u64 {
                return Err(IoError::LimitExceeded {
                    resource: "remaining asset bytes",
                    actual,
                    maximum: limit as u64,
                });
            }
            Ok(())
        };
        check_length(length)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length as usize)
            .map_err(io::Error::other)?;
        let mut buf = [0; 64 * 1024];
        let mut reader = file.take(length.saturating_add(1));
        loop {
            if cancellation.is_cancelled() {
                return Err(IoError::Cancelled);
            }
            let count = reader.read(&mut buf)?;
            if count == 0 {
                break;
            }
            let actual = bytes.len() as u64 + count as u64;
            check_length(actual)?;
            if actual > length {
                return Err(io::Error::other("asset grew while capturing snapshot").into());
            }
            bytes.extend_from_slice(&buf[..count]);
        }
        let final_metadata = reader.get_ref().metadata()?;
        if bytes.len() as u64 != length
            || final_metadata.len() != length
            || final_metadata.modified()? != opened.modified()?
        {
            return Err(io::Error::other("asset changed while capturing snapshot").into());
        }
        Ok(Some(bytes.into()))
    }
}

fn path_error(error: SessionError) -> IoError {
    if error.kind == Kind::PathExcluded {
        IoError::OutsideRoot
    } else {
        io::Error::other(error).into()
    }
}
