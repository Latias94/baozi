use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{
    AssetHandle, AssetIo, AssetPath, AssetStream, CancellationToken, IoError, SharedByteBudget,
};

/// A borrowed chunk from one opened asset.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct AssetRead<'a> {
    /// Path passed to the backend.
    pub path: &'a AssetPath,
    /// Identifies one successful open within this wrapper.
    pub open_id: usize,
    /// Offset of the first byte within the opened asset.
    pub offset: u64,
    /// Unmodified bytes opened in memory or read from a stream.
    pub bytes: &'a [u8],
}

type Observe<F> = fn(&F, AssetRead<'_>);

/// Wraps an asset backend and observes the bytes opened or read by the caller.
///
/// Memory assets invoke the observer once per open and retain the same shared allocation.
/// Streams invoke it on each successful nonempty read. Seeks themselves are not observed.
/// For loaders that rewind or probe only part of a file, use [`Self::with_read_events`] to
/// distinguish overlapping reads and separate opens. The wrapper never reads ahead to hash
/// bytes the caller did not request.
pub struct ObservingAssetIo<I, F> {
    inner: I,
    observer: Arc<F>,
    observe: Observe<F>,
    next_open: AtomicUsize,
}

impl<I, F> ObservingAssetIo<I, F> {
    /// Wraps `inner` with a synchronous path-and-bytes callback.
    pub fn new(inner: I, observer: F) -> Self
    where
        F: Fn(&AssetPath, &[u8]) + Send + Sync + 'static,
    {
        Self::from_parts(inner, observer, |observer, event| {
            observer(event.path, event.bytes)
        })
    }

    /// Wraps `inner` with a callback that also receives each chunk's offset and open identity.
    pub fn with_read_events(inner: I, observer: F) -> Self
    where
        F: Fn(AssetRead<'_>) + Send + Sync + 'static,
    {
        Self::from_parts(inner, observer, |observer, event| observer(event))
    }

    /// Borrows the wrapped backend.
    pub fn inner(&self) -> &I {
        &self.inner
    }

    /// Consumes the wrapper and returns the wrapped backend.
    pub fn into_inner(self) -> I {
        self.inner
    }

    fn from_parts(inner: I, observer: F, observe: Observe<F>) -> Self {
        Self {
            inner,
            observer: Arc::new(observer),
            observe,
            next_open: AtomicUsize::new(0),
        }
    }
}

impl<I: fmt::Debug, F> fmt::Debug for ObservingAssetIo<I, F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ObservingAssetIo")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl<I: AssetIo, F: Send + Sync + 'static> AssetIo for ObservingAssetIo<I, F> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        let handle = self.inner.open(path)?;
        let open_id = self.next_open.fetch_add(1, Ordering::Relaxed);
        Ok(match handle {
            AssetHandle::Bytes(bytes) => {
                (self.observe)(
                    &self.observer,
                    AssetRead {
                        path,
                        open_id,
                        offset: 0,
                        bytes: &bytes,
                    },
                );
                AssetHandle::Bytes(bytes)
            }
            AssetHandle::Stream(stream) => AssetHandle::Stream(Box::new(ObservedStream {
                stream,
                observer: self.observer.clone(),
                observe: self.observe,
                path: path.clone(),
                open_id,
                offset: None,
            })),
        })
    }

    fn exists(&self, path: &AssetPath) -> bool {
        self.inner.exists(path)
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        self.inner.resolve(origin, reference)
    }

    fn check_resolved_reference(
        &self,
        origin: &AssetPath,
        path: &AssetPath,
    ) -> Result<(), IoError> {
        self.inner.check_resolved_reference(origin, path)
    }

    fn list_dir(&self, dir: &AssetPath) -> Result<Vec<AssetPath>, IoError> {
        self.inner.list_dir(dir)
    }

    fn list_dir_bounded(
        &self,
        dir: &AssetPath,
        max_entries: usize,
        budget: &SharedByteBudget,
        cancellation: &CancellationToken,
    ) -> Result<Vec<AssetPath>, IoError> {
        self.inner
            .list_dir_bounded(dir, max_entries, budget, cancellation)
    }
}

struct ObservedStream<F> {
    stream: Box<dyn AssetStream>,
    observer: Arc<F>,
    observe: Observe<F>,
    path: AssetPath,
    open_id: usize,
    offset: Option<u64>,
}

impl<F> Read for ObservedStream<F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let offset = match self.offset.take() {
            Some(offset) => offset,
            None => self.stream.stream_position()?,
        };
        let count = self.stream.read(buffer)?;
        let bytes = buffer
            .get(..count)
            .ok_or_else(|| io::Error::other("asset stream returned an invalid byte count"))?;
        self.offset = Some(
            offset
                .checked_add(count as u64)
                .ok_or_else(|| io::Error::other("asset stream read offset overflowed"))?,
        );
        if !bytes.is_empty() {
            (self.observe)(
                &self.observer,
                AssetRead {
                    path: &self.path,
                    open_id: self.open_id,
                    offset,
                    bytes,
                },
            );
        }
        Ok(count)
    }
}

impl<F> Seek for ObservedStream<F> {
    fn seek(&mut self, at: SeekFrom) -> io::Result<u64> {
        self.offset = None;
        let offset = self.stream.seek(at)?;
        self.offset = Some(offset);
        Ok(offset)
    }
}

impl<F: Send + Sync> AssetStream for ObservedStream<F> {
    fn len_hint(&self) -> Option<u64> {
        self.stream.len_hint()
    }
}
