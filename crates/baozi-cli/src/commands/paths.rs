//! Compare filesystem destinations, including aliases and planned files that do not exist yet.

use std::fs::{self, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) enum FileKey {
    Path(PathBuf),
    #[cfg(unix)]
    Inode(u64, u64),
}

pub(super) struct FileIdentity {
    pub(super) path: PathBuf,
    pub(super) metadata: Option<Metadata>,
}

impl FileIdentity {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        let path = canonical_destination(path)?;
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Self { path, metadata })
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = FileKey> + '_ {
        #[cfg(unix)]
        let inode = self.metadata.as_ref().map(|metadata| {
            use std::os::unix::fs::MetadataExt;
            FileKey::Inode(metadata.dev(), metadata.ino())
        });
        #[cfg(not(unix))]
        let inode = None;
        std::iter::once(FileKey::Path(path_key(&self.path))).chain(inode)
    }
}

pub(super) fn same_file_path(left: &Path, right: &Path) -> io::Result<bool> {
    let left = FileIdentity::read(left)?;
    let right = FileIdentity::read(right)?;
    Ok(left
        .keys()
        .any(|key| right.keys().any(|other| key == other)))
}

pub(super) fn path_key(path: &Path) -> PathBuf {
    // Existing aliases on Unix also compare by inode. Reserve case variants of
    // future names on platforms that usually use case-insensitive volumes.
    if cfg!(any(windows, target_os = "macos")) {
        if let Some(path) = path.to_str() {
            return path.to_lowercase().into();
        }
        return path.as_os_str().to_ascii_lowercase().into();
    }
    path.to_owned()
}

pub(super) fn canonical_destination(path: &Path) -> io::Result<PathBuf> {
    resolve_path(std::path::absolute(path)?, 0)
}

fn resolve_path(path: PathBuf, depth: usize) -> io::Result<PathBuf> {
    if depth == 40 {
        return Err(io::Error::other("too many filesystem links"));
    }
    for ancestor in path.ancestors() {
        match fs::canonicalize(ancestor) {
            Ok(mut resolved) => {
                for component in path.strip_prefix(ancestor).expect("ancestor").components() {
                    match component {
                        Component::Normal(name) => resolved.push(name),
                        Component::CurDir => {}
                        _ => return Err(io::Error::other("unresolved parent directory component")),
                    }
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if fs::symlink_metadata(ancestor).is_ok_and(|m| m.is_symlink()) {
                    let target = fs::read_link(ancestor)?;
                    let parent = ancestor.parent().expect("symlink has a parent");
                    let suffix = path.strip_prefix(ancestor).expect("ancestor");
                    return resolve_path(parent.join(target).join(suffix), depth + 1);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "filesystem root not found",
    ))
}
