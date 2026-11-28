//! Asset handles and pluggable I/O backends.

use std::collections::HashMap;
use std::fmt;
use std::io::{Cursor, Error, ErrorKind, Read, Seek};
use std::sync::Arc;

use crate::{AssetPath, IoError};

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
pub enum AssetHandle {
    /// Immutable bytes that can be shared without copying.
    Bytes(Arc<[u8]>),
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

/// Opens primary assets and resolves references declared by those assets.
pub trait AssetIo: Send + Sync {
    /// Opens data at the given backend path.
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError>;

    /// Returns whether the asset is accessible in this backend.
    fn exists(&self, path: &AssetPath) -> bool {
        self.open(path).is_ok()
    }

    /// Resolve a sidecar before opening it. Override this method to enforce
    /// backend policy or to resolve relative references against a URI origin.
    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        Ok(origin.resolve_from_file(reference)?)
    }
}

/// An in-memory asset namespace that shares payloads with its callers.
/// References from URI origins use RFC 3986 resolution.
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
    assets: HashMap<AssetPath, Arc<[u8]>>,
}

impl MemoryAssetIo {
    /// Creates an empty in-memory namespace.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces the bytes at `path`, reusing an existing `Arc<[u8]>` as-is.
    pub fn insert(&mut self, path: AssetPath, bytes: impl Into<Arc<[u8]>>) {
        self.assets.insert(path, bytes.into());
    }

    /// Borrows the shared bytes stored at `path`.
    pub fn get(&self, path: &AssetPath) -> Option<&Arc<[u8]>> {
        self.assets.get(path)
    }

    /// Removes an asset and returns its shared bytes if it was present.
    pub fn remove(&mut self, path: &AssetPath) -> Option<Arc<[u8]>> {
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
        Ok(AssetHandle::Bytes(Arc::clone(bytes)))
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_io_clones_share_payloads_but_keep_independent_entries() {
        let path = AssetPath::new("model.bin").unwrap();
        let shared: Arc<[u8]> = Arc::from(&b"original"[..]);
        let mut original = MemoryAssetIo::new();
        assert!(original.is_empty());
        original.insert(path.clone(), Arc::clone(&shared));

        let mut cloned = original.clone();
        assert!(Arc::ptr_eq(cloned.get(&path).unwrap(), &shared));
        cloned.insert(path.clone(), b"replacement".to_vec());
        assert_eq!(cloned.len(), 1);
        assert_eq!(cloned.remove(&path).unwrap().as_ref(), b"replacement");
        assert!(cloned.is_empty());
        assert!(cloned.remove(&path).is_none());
        assert!(Arc::ptr_eq(original.get(&path).unwrap(), &shared));
    }

    #[test]
    fn cursor_length_hint_covers_owned_and_borrowed_buffers() {
        let mut cursor = Cursor::new(b"asset".to_vec());
        cursor.set_position(2);
        assert_eq!(cursor.len_hint(), Some(5));
        assert_eq!(Cursor::new(&b"bin"[..]).len_hint(), Some(3));
    }
}
