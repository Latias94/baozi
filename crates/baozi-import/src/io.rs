//! Asset handles and pluggable I/O backends.

mod observing;

use baozi_core::SharedBytes;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{Cursor, Error, ErrorKind, Read, Seek};
use std::mem::size_of;

use crate::{AssetPath, CancellationToken, IoError, SharedByteBudget};

pub use observing::{AssetRead, ObservingAssetIo};

const DIRECTORY_LISTING_BYTES: &str = "directory listing bytes";

/// A readable, seekable asset stream.
pub trait AssetStream: Read + Seek + Send {
    /// Returns an optional length estimate in bytes. Import admission uses the stream's
    /// seekable length instead of this hint.
    fn len_hint(&self) -> Option<u64> {
        None
    }
}

impl<T: AsRef<[u8]> + Send> AssetStream for Cursor<T> {
    fn len_hint(&self) -> Option<u64> {
        Some(self.get_ref().as_ref().len() as u64)
    }
}

/// An opened asset, backed by shared immutable bytes or a seekable stream.
#[non_exhaustive]
pub enum AssetHandle {
    /// Immutable bytes that can be shared without copying.
    Bytes(SharedBytes),
    /// An owned, readable, seekable handle.
    Stream(Box<dyn AssetStream>),
}

impl fmt::Debug for AssetHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) => formatter
                .debug_struct("Bytes")
                .field("len", &bytes.len())
                .finish(),
            Self::Stream(_) => formatter.write_str("Stream(..)"),
        }
    }
}

/// Opens assets and discovers or resolves their sidecars.
pub trait AssetIo: Send + Sync {
    /// Opens data at the given backend path.
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError>;

    /// Returns whether the asset is accessible in this backend.
    fn exists(&self, path: &AssetPath) -> bool {
        self.open(path).is_ok()
    }

    /// Resolves a sidecar before opening it. The default resolves local relative paths
    /// and treats absolute paths and URIs as independent references.
    ///
    /// Overrides that use [`AssetPath::resolve_uri_relative`] apply RFC 3986 resolution,
    /// which can change the scheme, host, or port. Backends can enforce a same-origin
    /// URI policy with [`AssetPath::resolve_uri_same_origin`].
    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        Ok(origin.resolve_from_file(reference)?)
    }

    /// Checks a nested asset path already resolved in this backend's namespace.
    ///
    /// The default uses [`Self::resolve`] with `path.as_str()` and returns
    /// [`IoError::ExternalDenied`] if the result differs.
    /// Override to enforce the reference policy directly when resolved paths cannot round-trip
    /// through the resolver. Authored references use [`Self::resolve`] for admission.
    fn check_resolved_reference(
        &self,
        origin: &AssetPath,
        path: &AssetPath,
    ) -> Result<(), IoError> {
        if self.resolve(origin, path.as_str())? == *path {
            Ok(())
        } else {
            Err(IoError::ExternalDenied)
        }
    }

    /// Lists distinct direct children in ascending path order, including directories.
    /// Returned paths are in the backend's namespace. For local namespaces,
    /// `AssetPath::new(".")` refers to the relative root.
    /// The default returns [`IoError::Unsupported`].
    fn list_dir(&self, _dir: &AssetPath) -> Result<Vec<AssetPath>, IoError> {
        Err(IoError::Unsupported)
    }

    /// Lists direct children with an entry limit, a shared byte budget, and cooperative
    /// cancellation. Each result charges its UTF-8 paths and `AssetPath` slots to `budget`.
    /// The default wraps [`Self::list_dir`] and checks and charges the returned listing.
    /// Overrides can use [`SharedByteBudget::reserve_io`] before allocating the result.
    /// That method returns a structured [`IoError::LimitExceeded`] if the bytes exceed the budget.
    /// Commit the reservation on success to keep the bytes charged for the lifetime of the budget.
    fn list_dir_bounded(
        &self,
        dir: &AssetPath,
        max_entries: usize,
        budget: &SharedByteBudget,
        cancellation: &CancellationToken,
    ) -> Result<Vec<AssetPath>, IoError> {
        check_cancelled(cancellation)?;
        let listing = self.list_dir(dir);
        check_cancelled(cancellation)?;
        let children = listing?;
        check_directory_count(children.len(), max_entries)?;
        let mut bytes = 0;
        for path in &children {
            check_cancelled(cancellation)?;
            bytes = directory_bytes_with_path(bytes, path.as_str().len())?;
        }
        let reservation = budget.reserve_io(DIRECTORY_LISTING_BYTES, bytes)?;
        check_cancelled(cancellation)?;
        reservation.commit();
        Ok(children)
    }
}

/// An in-memory asset namespace that shares payloads with its callers.
/// References from URI origins use RFC 3986 resolution, including changes of scheme,
/// host, or port.
/// Directory listings support local paths and infer directories from stored descendants.
///
/// # Examples
///
/// ```
/// use baozi_import::{AssetHandle, AssetIo, AssetPath, MemoryAssetIo};
///
/// let origin = AssetPath::new("https://example.org/models/car.obj?v=1")?;
/// let library = AssetPath::new("https://example.org/materials/car%20paint.mtl")?;
/// let mut io = MemoryAssetIo::new();
/// io.insert(library.clone(), b"newmtl paint\n".as_slice());
///
/// let resolved = io.resolve(&origin, "../materials/car%20paint.mtl")?;
/// assert_eq!(resolved, library);
/// let AssetHandle::Bytes(bytes) = io.open(&resolved)? else {
///     unreachable!("MemoryAssetIo opens shared bytes");
/// };
/// assert_eq!(bytes.as_ref(), b"newmtl paint\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct MemoryAssetIo {
    assets: HashMap<AssetPath, SharedBytes>,
}

impl MemoryAssetIo {
    /// Creates an empty in-memory namespace.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces the bytes at `path`, reusing an existing `SharedBytes` as-is.
    pub fn insert(&mut self, path: AssetPath, bytes: impl Into<SharedBytes>) {
        self.assets.insert(path, bytes.into());
    }

    /// Borrows the shared bytes stored at `path`.
    pub fn get(&self, path: &AssetPath) -> Option<&SharedBytes> {
        self.assets.get(path)
    }

    /// Removes an asset and returns its shared bytes if it was present.
    pub fn remove(&mut self, path: &AssetPath) -> Option<SharedBytes> {
        self.assets.remove(path)
    }

    /// Returns the number of stored assets.
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Returns whether the namespace contains any assets.
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }
}

impl AssetIo for MemoryAssetIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        let bytes = self
            .get(path)
            .ok_or_else(|| Error::from(ErrorKind::NotFound))?;
        Ok(AssetHandle::Bytes(bytes.clone()))
    }

    fn exists(&self, path: &AssetPath) -> bool {
        self.assets.contains_key(path)
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        if origin.is_uri() {
            Ok(origin.resolve_uri_relative(reference)?)
        } else {
            Ok(origin.resolve_from_file(reference)?)
        }
    }

    fn check_resolved_reference(
        &self,
        _origin: &AssetPath,
        _path: &AssetPath,
    ) -> Result<(), IoError> {
        // References can address the entire in-memory namespace.
        Ok(())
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
        list_indexed_dir(self.assets.keys(), dir, false, max_entries, budget, || {
            check_cancelled(cancellation)
        })
    }
}

pub(crate) fn check_cancelled(cancellation: &CancellationToken) -> Result<(), IoError> {
    if cancellation.is_cancelled() {
        Err(IoError::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) fn check_directory_count(count: usize, max_entries: usize) -> Result<(), IoError> {
    IoError::check_limit("directory entries", count as u64, max_entries as u64)
}

/// Checks the running footprint before staging another entry, without charging it.
pub(crate) fn check_directory_path_bytes(
    budget: &SharedByteBudget,
    bytes: u64,
    path_len: usize,
) -> Result<u64, IoError> {
    let bytes = directory_bytes_with_path(bytes, path_len)?;
    budget.check_io(DIRECTORY_LISTING_BYTES, bytes)?;
    Ok(bytes)
}

pub(crate) fn list_indexed_dir<'a>(
    paths: impl Iterator<Item = &'a AssetPath>,
    dir: &AssetPath,
    explicit_directory: bool,
    max_entries: usize,
    budget: &SharedByteBudget,
    checkpoint: impl Fn() -> Result<(), IoError>,
) -> Result<Vec<AssetPath>, IoError> {
    checkpoint()?;
    if dir.is_uri() {
        return Err(IoError::UnsupportedPath);
    }
    let mut has_exact_path = false;
    let mut children = HashSet::new();
    let mut bytes = 0;
    for path in paths {
        checkpoint()?;
        has_exact_path |= path == dir;
        if let Some(child) = path.child_of(dir)
            && !children.contains(child)
        {
            check_directory_count(children.len().saturating_add(1), max_entries)?;
            bytes = check_directory_path_bytes(budget, bytes, child.len())?;
            children.try_reserve(1).map_err(Error::other)?;
            children.insert(child);
        }
    }
    checkpoint()?;
    if children.is_empty() && !dir.is_relative_root() && !explicit_directory {
        let kind = if has_exact_path {
            ErrorKind::NotADirectory
        } else {
            ErrorKind::NotFound
        };
        return Err(Error::from(kind).into());
    }

    copy_directory_paths(children.into_iter(), None, budget, bytes, checkpoint)
}

pub(crate) fn copy_directory_paths<'a>(
    paths: impl ExactSizeIterator<Item = &'a str>,
    parent: Option<&AssetPath>,
    budget: &SharedByteBudget,
    bytes: u64,
    checkpoint: impl Fn() -> Result<(), IoError>,
) -> Result<Vec<AssetPath>, IoError> {
    let (prefix, separator) = parent.map_or(("", ""), |dir| (dir.as_str(), "/"));
    checkpoint()?;
    let reservation = budget.reserve_io(DIRECTORY_LISTING_BYTES, bytes)?;
    let mut listing = Vec::new();
    listing
        .try_reserve_exact(paths.len())
        .map_err(Error::other)?;
    for path in paths {
        checkpoint()?;
        let path = AssetPath::try_from_normalized_parts(&[prefix, separator, path])
            .map_err(Error::other)?;
        listing.push(path);
    }
    listing.sort_unstable();
    checkpoint()?;
    reservation.commit();
    Ok(listing)
}

fn directory_bytes_with_path(bytes: u64, path_len: usize) -> Result<u64, IoError> {
    bytes
        .checked_add(path_len as u64)
        .and_then(|total| total.checked_add(size_of::<AssetPath>() as u64))
        .ok_or_else(|| Error::other("directory listing byte count overflow").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_io_clones_share_payloads_but_keep_independent_entries() {
        let path = AssetPath::new("model.bin").unwrap();
        let shared: SharedBytes = SharedBytes::from(&b"original"[..]);
        let mut original = MemoryAssetIo::new();
        assert!(original.is_empty());
        original.insert(path.clone(), shared.clone());

        let mut cloned = original.clone();
        assert!(SharedBytes::ptr_eq(cloned.get(&path).unwrap(), &shared));
        cloned.insert(path.clone(), b"replacement".to_vec());
        assert_eq!(cloned.len(), 1);
        assert_eq!(cloned.remove(&path).unwrap().as_ref(), b"replacement");
        assert!(cloned.is_empty());
        assert!(cloned.remove(&path).is_none());
        assert!(SharedBytes::ptr_eq(original.get(&path).unwrap(), &shared));
    }

    #[test]
    fn cursor_length_hint_covers_owned_and_borrowed_buffers() {
        let mut cursor = Cursor::new(b"asset".to_vec());
        cursor.set_position(2);
        assert_eq!(cursor.len_hint(), Some(5));
        assert_eq!(Cursor::new(&b"bin"[..]).len_hint(), Some(3));
    }
}
