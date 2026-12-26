//! Compare filesystem destinations, including aliases and planned files that do not exist yet.

use std::collections::HashSet;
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
    canonical_alias: Option<PathBuf>,
}

impl FileIdentity {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        let path = canonical_destination(path)?;
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            metadata,
            canonical_alias: None,
        })
    }

    pub(super) fn read_output(path: &Path) -> io::Result<Self> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) if crate::session_support::is_reparse_redirect(&metadata) => {
                return Err(io::Error::other(format!(
                    "output is a symlink: {}",
                    path.display()
                )));
            }
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::other("missing output filename"))?;
        if path
            .as_os_str()
            .as_encoded_bytes()
            .rsplit(|&byte| std::path::is_separator(char::from(byte)))
            .next()
            != Some(name.as_encoded_bytes())
        {
            return Err(io::Error::other(
                "expected an output filename without a trailing separator or dot component",
            ));
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        // Resolve directory aliases without ever following a symlink at the output leaf.
        let destination =
            canonical_destination(parent.unwrap_or_else(|| Path::new(".")))?.join(name);
        // Existing leaf aliases (such as Windows short names) also need a key.
        // Use this resolution only for comparisons, never as the write destination.
        let canonical_alias = if metadata.is_some() {
            let canonical = path_key(&fs::canonicalize(path)?);
            (canonical != path_key(&destination)).then_some(canonical)
        } else {
            None
        };
        Ok(Self {
            path: destination,
            metadata,
            canonical_alias,
        })
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = FileKey> + '_ {
        #[cfg(unix)]
        let inode = self.metadata.as_ref().map(|metadata| {
            use std::os::unix::fs::MetadataExt;
            FileKey::Inode(metadata.dev(), metadata.ino())
        });
        #[cfg(not(unix))]
        let inode = None;
        std::iter::once(FileKey::Path(path_key(&self.path)))
            .chain(self.canonical_alias.iter().cloned().map(FileKey::Path))
            .chain(inode)
    }

    pub(super) fn aliases(&self, other: &Self) -> bool {
        self.keys()
            .any(|key| other.keys().any(|other| key == other))
    }
}

pub(super) struct ProtectedInputs(Vec<ProtectedInput>);

struct ProtectedInput {
    requested: PathBuf,
    initial: FileIdentity,
    #[cfg(windows)]
    initial_file: Option<fs::File>,
}

impl ProtectedInputs {
    pub(super) fn snapshot<'a>(inputs: impl IntoIterator<Item = &'a Path>) -> io::Result<Self> {
        let mut protected = Vec::new();
        for path in inputs {
            let initial = FileIdentity::read(path)?;
            #[cfg(windows)]
            let initial_file = initial
                .metadata
                .as_ref()
                .filter(|metadata| metadata.is_file())
                .map(|_| fs::File::open(&initial.path))
                .transpose()?;
            protected.push(ProtectedInput {
                requested: path.to_owned(),
                initial,
                #[cfg(windows)]
                initial_file,
            });
        }
        Ok(Self(protected))
    }

    pub(super) fn check_outputs<'a>(
        &self,
        outputs: impl IntoIterator<Item = &'a Path>,
    ) -> io::Result<()> {
        let current = self
            .0
            .iter()
            .map(|input| FileIdentity::read(&input.requested))
            .collect::<io::Result<Vec<_>>>()?;
        let input_keys: HashSet<_> = self
            .0
            .iter()
            .map(|input| &input.initial)
            .chain(&current)
            .flat_map(FileIdentity::keys)
            .collect();
        for path in outputs {
            let output = FileIdentity::read_output(path)?;
            let collision = || {
                io::Error::other(format!(
                    "refusing to overwrite input with output {}",
                    path.display()
                ))
            };
            if output.keys().any(|key| input_keys.contains(&key))
                || output
                    .path
                    .ancestors()
                    .skip(1)
                    .any(|parent| input_keys.contains(&FileKey::Path(path_key(parent))))
            {
                return Err(collision());
            }
            #[cfg(windows)]
            for (input, current) in self.0.iter().zip(&current) {
                if windows_hardlink_alias(&output, &input.initial, input.initial_file.as_ref())?
                    || windows_hardlink_alias(&output, current, None)?
                {
                    return Err(collision());
                }
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn windows_hardlink_alias(
    output: &FileIdentity,
    input: &FileIdentity,
    saved: Option<&fs::File>,
) -> io::Result<bool> {
    use std::os::windows::fs::MetadataExt as _;

    let saved_metadata = saved.map(fs::File::metadata).transpose()?;
    let Some((dest, source)) = output
        .metadata
        .as_ref()
        .zip(saved_metadata.as_ref().or(input.metadata.as_ref()))
    else {
        return Ok(false);
    };
    if !dest.is_file()
        || !source.is_file()
        || dest.file_size() != source.file_size()
        || dest.creation_time() != source.creation_time()
        || dest.last_write_time() != source.last_write_time()
    {
        return Ok(false);
    }
    let dest = fs::File::open(&output.path)?;
    let opened;
    let source = if let Some(file) = saved {
        file
    } else {
        opened = fs::File::open(&input.path)?;
        &opened
    };
    dest.try_lock_shared()?;
    match source.try_lock() {
        Ok(()) => {
            source.unlock()?;
            Ok(false)
        }
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

pub(super) fn same_file_path(left: &Path, right: &Path) -> io::Result<bool> {
    Ok(FileIdentity::read(left)?.aliases(&FileIdentity::read(right)?))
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

#[cfg(any(unix, windows))]
#[test]
fn output_identity_rejects_redirects() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = root.join("target");
    let alias = root.join("alias");
    fs::create_dir(&target).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &alias).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .current_dir(&root)
            .args(["/c", "mklink", "/J", "alias", "target"])
            .status()
            .unwrap()
            .success()
    );
    assert!(FileIdentity::read_output(&alias).is_err());
}
