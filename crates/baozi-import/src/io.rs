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

impl AssetStream for Cursor<Arc<[u8]>> {
    fn len_hint(&self) -> Option<u64> {
        Some(self.get_ref().len() as u64)
    }
}

/// An opened asset, backed by shared immutable bytes or a seekable stream.
pub enum AssetHandle {
    Bytes(Arc<[u8]>),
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
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError>;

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
#[derive(Debug, Default)]
pub struct MemoryAssetIo {
    assets: HashMap<AssetPath, Arc<[u8]>>,
}

impl MemoryAssetIo {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces the bytes at `path` without copying the payload.
    pub fn insert(&mut self, path: AssetPath, bytes: Arc<[u8]>) {
        self.assets.insert(path, bytes);
    }
}

impl AssetIo for MemoryAssetIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        let bytes = self
            .assets
            .get(path)
            .ok_or_else(|| Error::from(ErrorKind::NotFound))?;
        Ok(AssetHandle::Bytes(Arc::clone(bytes)))
    }

    fn exists(&self, path: &AssetPath) -> bool {
        self.assets.contains_key(path)
    }
}
