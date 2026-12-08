//! Pin directory grants to their startup identities for the lifetime of the server.

use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};

use baozi::session::{SessionError, SessionErrorKind, SessionRequest};

use crate::session_support::checked_directory;

#[cfg(unix)]
type Identity = (u64, u64);
#[cfg(not(unix))]
type Identity = std::time::SystemTime;

struct PinnedRoot {
    configured: PathBuf,
    canonical: PathBuf,
    identity: Identity,
    // Holding an open directory prevents reuse of its inode after removal.
    #[cfg(unix)]
    _directory: fs::File,
}

impl PinnedRoot {
    fn new(path: &Path) -> Result<Self, SessionError> {
        let checked = checked_directory(path, false)?;
        let configured = std::path::absolute(path).map_err(|error| excluded(path, error))?;
        let identity = directory_identity(&checked)?;
        let canonical = fs::canonicalize(&checked).map_err(|error| excluded(path, error))?;
        #[cfg(unix)]
        let directory = {
            let directory = fs::File::open(&canonical).map_err(|error| excluded(path, error))?;
            let metadata = directory
                .metadata()
                .map_err(|error| excluded(path, error))?;
            if !metadata.is_dir()
                || metadata_identity(&metadata).map_err(|error| excluded(path, error))? != identity
            {
                return Err(excluded(path, "authorized directory changed while opening"));
            }
            directory
        };
        let root = Self {
            configured,
            canonical,
            identity,
            #[cfg(unix)]
            _directory: directory,
        };
        root.recheck()?;
        Ok(root)
    }

    fn recheck(&self) -> Result<(), SessionError> {
        let checked = checked_directory(&self.configured, false)?;
        let canonical = checked_directory(&self.canonical, false)?;
        let resolved = fs::canonicalize(&checked).map_err(|error| excluded(&checked, error))?;
        if resolved != self.canonical
            || directory_identity(&checked)? != self.identity
            || directory_identity(&canonical)? != self.identity
        {
            return Err(excluded(
                &self.configured,
                "authorized directory changed since startup",
            ));
        }
        Ok(())
    }

    fn grant(&self) -> PathBuf {
        // NativeRoot resolves this verified spelling and accepts requests using
        // either spelling, including on filesystems with case-insensitive paths.
        self.configured.clone()
    }
}

fn directory_identity(path: &Path) -> Result<Identity, SessionError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| excluded(path, error))?;
    if !metadata.is_dir() {
        return Err(excluded(path, "authorized root must be a directory"));
    }
    metadata_identity(&metadata).map_err(|error| excluded(path, error))
}

fn metadata_identity(metadata: &Metadata) -> std::io::Result<Identity> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    metadata.created()
}

fn excluded(path: &Path, message: impl std::fmt::Display) -> SessionError {
    SessionError::new(
        SessionErrorKind::PathExcluded,
        format!("{}: {message}", path.display()),
    )
}

pub(super) struct AuthorizedRoots {
    asset: Option<PinnedRoot>,
    export: Option<PinnedRoot>,
    recipe: Option<PinnedRoot>,
    recipe_entry: Option<PathBuf>,
}

impl AuthorizedRoots {
    pub(super) fn new(
        asset: Option<&Path>,
        export: Option<&Path>,
        recipe: Option<&Path>,
    ) -> Result<Self, SessionError> {
        Ok(Self {
            asset: asset.map(PinnedRoot::new).transpose()?,
            export: export.map(PinnedRoot::new).transpose()?,
            recipe: recipe
                .and_then(Path::parent)
                .map(PinnedRoot::new)
                .transpose()?,
            recipe_entry: recipe.map(Path::to_owned),
        })
    }

    pub(super) fn recipe_entry(&self) -> Option<&Path> {
        self.recipe_entry.as_deref()
    }

    pub(super) fn asset_root(&self) -> Option<PathBuf> {
        self.asset.as_ref().map(PinnedRoot::grant)
    }

    pub(super) fn export_root(&self) -> Option<PathBuf> {
        self.export.as_ref().map(PinnedRoot::grant)
    }

    pub(super) fn disk_root(&self, entry: &Path) -> Result<Option<PathBuf>, SessionError> {
        if entry
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(excluded(entry, "expected a canonical disk entry"));
        }
        let grant = [&self.recipe, &self.asset]
            .into_iter()
            .flatten()
            .find(|root| entry.starts_with(&root.canonical));
        if let Some(root) = grant {
            root.recheck()?;
            if let Some(asset) = &self.asset {
                asset.recheck()?;
                return Ok(Some(asset.grant()));
            }
            return Ok(Some(root.grant()));
        }
        Ok(None)
    }

    pub(super) fn check(&self, request: &SessionRequest) -> Result<(), SessionError> {
        // An edit without a source override can capture assets through the host grant.
        // Queries and standalone builds read their already locked asset snapshots.
        let materializes = match request {
            SessionRequest::Edit(edit) => {
                if edit
                    .asset_ingest
                    .as_ref()
                    .is_none_or(|source| source.asset_root.is_some())
                    && let Some(root) = &self.asset
                {
                    root.recheck()?;
                }
                edit.materialize.is_some()
            }
            SessionRequest::Build(build) => build.materialize.is_some(),
            _ => false,
        };
        if materializes && let Some(root) = &self.export {
            root.recheck()?;
        }
        Ok(())
    }
}
