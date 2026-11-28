use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, PoisonError};

#[cfg(feature = "archive")]
use crate::ZipAssetIo;
use crate::control::check_cancelled;
use crate::limits::check_limit;
use crate::{
    AssetHandle, AssetIo, AssetPath, AssetStream, Diagnostic, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, Importer, IoError, ProgressEvent,
};

pub(crate) const PROBE_BYTES: usize = 4096;
const READ_CHUNK: usize = 64 * 1024;
type SharedBytes = Arc<[u8]>;

/// Per-import resource access, diagnostics, options, and progress.
pub struct ImportContext<'a> {
    importer: &'a Importer,
    io: Option<&'a dyn AssetIo>,
    path: AssetPath,
    primary: Option<AssetHandle>,
    primary_bytes: u64,
    cache: HashMap<AssetPath, Result<SharedBytes, ImportError>>,
    files: usize,
    byte_budget: Arc<ByteBudget>,
    diagnostics: Vec<Diagnostic>,
    loaded_assets: Vec<AssetPath>,
}

impl fmt::Debug for ImportContext<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportContext")
            .field("path", &self.path)
            .field("mode", &self.mode())
            .field("has_io", &self.io.is_some())
            .field("files", &self.files)
            .field("total_bytes", &self.byte_budget.used())
            .field("diagnostics", &self.diagnostics.len())
            .finish_non_exhaustive()
    }
}

impl<'a> ImportContext<'a> {
    pub(crate) fn new(
        importer: &'a Importer,
        io: Option<&'a dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<Self, ImportError> {
        let mut context = Self {
            importer,
            io,
            path: path.clone(),
            primary: None,
            primary_bytes: 0,
            cache: HashMap::new(),
            files: 1,
            byte_budget: Arc::new(ByteBudget::new(importer.limits.max_total_bytes, 0)),
            diagnostics: Vec::new(),
            loaded_assets: vec![path.clone()],
        };
        let (handle, length) = context.bound(path, handle)?;
        context.reserve_bytes(path, length)?.commit();
        context.primary = Some(handle);
        context.primary_bytes = length;
        Ok(context)
    }

    pub fn source_path(&self) -> &AssetPath {
        &self.path
    }

    /// Opens the admitted primary data. Memory handles can be obtained repeatedly.
    /// Taking an unbuffered stream transfers the single opened handle to the plugin.
    pub fn open_primary(&mut self) -> Result<AssetHandle, ImportError> {
        self.check_cancelled()?;
        match &self.primary {
            Some(AssetHandle::Bytes(bytes)) => Ok(AssetHandle::Bytes(bytes.clone())),
            _ => self
                .primary
                .take()
                .ok_or_else(|| ImportErrorKind::StreamTaken.into()),
        }
    }

    pub fn read_primary(&mut self) -> Result<SharedBytes, ImportError> {
        let handle = self.open_primary()?;
        let bytes = self.buffer(&self.path, handle).inspect_err(|_| {
            self.byte_budget
                .release(std::mem::take(&mut self.primary_bytes));
        })?;
        self.primary = Some(AssetHandle::Bytes(bytes.clone()));
        Ok(bytes)
    }

    /// Opens the primary asset as a ZIP archive using this import's cancellation token
    /// and byte budget. The primary backing is already charged. Each verified entry
    /// is charged once, as it is decoded and cached by the archive.
    #[cfg(feature = "archive")]
    pub fn open_primary_zip(&mut self) -> Result<ZipAssetIo, ImportError> {
        let handle = self.open_primary()?;
        ZipAssetIo::with_budget(
            handle,
            self.limits(),
            self.importer.cancellation.clone(),
            Some(Arc::clone(&self.byte_budget)),
        )
    }

    /// Loads a reference relative to the asset that declared it.
    /// Reads of the same resolved sidecar reuse cached bytes or the original IO failure.
    /// Missing assets do not consume the file budget. Their failures are cached
    /// only while the cache has fewer than `max_files` entries. Limit and cancellation
    /// failures are neither cached nor charged against the file budget.
    pub fn read_relative(
        &mut self,
        origin: &AssetPath,
        reference: &str,
    ) -> Result<(AssetPath, SharedBytes), ImportError> {
        self.check_cancelled()?;
        let io = self
            .io
            .ok_or_else(|| ImportError::reference(origin, reference, IoError::NoBackend))?;
        let resolved = io.resolve(origin, reference);
        self.check_cancelled()?;
        let path = resolved.map_err(|error| ImportError::reference(origin, reference, error))?;
        if path == self.path {
            let bytes = if self.primary.is_some() {
                self.read_primary()?
            } else {
                self.reopen_primary(io, &path)?
            };
            return Ok((path, bytes));
        }
        if let Some(result) = self.cache.get(&path) {
            return result.clone().map(|bytes| (path, bytes));
        }
        let files = self.files.saturating_add(1);
        ImportLimits::check_count("files", files, self.limits().max_files)?;
        self.cache
            .try_reserve(1)
            .map_err(|_| ImportErrorKind::Allocation {
                resource: "asset cache",
                additional: 1,
            })?;
        let result = self.read_dependency(io, &path);
        if result.as_ref().is_err_and(|error| {
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded { .. } | ImportErrorKind::Cancelled
            )
        }) {
            return result.map(|bytes| (path, bytes));
        }
        let missing = result.as_ref().is_err_and(|error| {
            matches!(error.io_error(), Some(IoError::Io(source)) if source.kind() == io::ErrorKind::NotFound)
        });
        if !missing {
            self.files = files;
        }
        if result.is_ok() {
            self.loaded_assets.push(path.clone());
        }
        if !missing || self.cache.len() < self.limits().max_files {
            self.cache.insert(path.clone(), result.clone());
        }
        result.map(|bytes| (path, bytes))
    }

    pub fn limits(&self) -> &ImportLimits {
        &self.importer.limits
    }

    pub fn mode(&self) -> ImportMode {
        self.importer.mode
    }

    pub fn option<T: 'static>(&self) -> Option<&T> {
        self.importer.option()
    }

    pub fn warn(&mut self, diagnostic: Diagnostic) {
        if self.diagnostics.len() < self.limits().max_diagnostics {
            self.diagnostics.push(diagnostic);
        }
    }

    pub fn check_cancelled(&self) -> Result<(), ImportError> {
        check_cancelled(&self.importer.cancellation)
    }

    /// Accounts for a decoded embedded payload that does not pass through the IO backend.
    pub fn charge_embedded_bytes(&mut self, length: u64) -> Result<(), ImportError> {
        self.check_cancelled()?;
        check_limit("embedded bytes", length, self.limits().max_file_bytes)?;
        self.reserve_bytes(&self.path, length)?.commit();
        Ok(())
    }

    pub fn report_progress(&self, fraction: Option<f32>, stage: &str) -> Result<(), ImportError> {
        self.check_cancelled()?;
        if let Some(callback) = &self.importer.progress {
            callback(ProgressEvent {
                stage,
                fraction,
                path: &self.path,
            });
        }
        self.check_cancelled()
    }

    pub(crate) fn header<'b>(
        &'b mut self,
        buffer: &'b mut [u8; PROBE_BYTES],
    ) -> Result<&'b [u8], ImportError> {
        match self
            .primary
            .as_mut()
            .expect("primary handle has been admitted")
        {
            AssetHandle::Bytes(bytes) => Ok(&bytes[..bytes.len().min(PROBE_BYTES)]),
            AssetHandle::Stream(stream) => {
                let size = stream.len_hint().unwrap_or(0).min(PROBE_BYTES as u64) as usize;
                let read = stream.read_exact(&mut buffer[..size]);
                check_cancelled(&self.importer.cancellation)?;
                read.map_err(|error| ImportError::asset(&self.path, error))?;
                let rewind = stream.rewind();
                check_cancelled(&self.importer.cancellation)?;
                rewind
                    .map(|()| &buffer[..size])
                    .map_err(|error| ImportError::asset(&self.path, error))
            }
        }
    }

    pub(crate) fn finish(self) -> (Vec<Diagnostic>, Vec<AssetPath>) {
        (self.diagnostics, self.loaded_assets)
    }

    fn read_dependency(
        &mut self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<SharedBytes, ImportError> {
        let (handle, length) = self.open_bounded(io, path)?;
        let charge = self.reserve_bytes(path, length)?;
        let bytes = self.buffer(path, handle)?;
        charge.commit();
        Ok(bytes)
    }

    fn reopen_primary(
        &mut self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<SharedBytes, ImportError> {
        let (handle, length) = self.open_bounded(io, path)?;
        let charge = self.reserve_bytes(path, length.saturating_sub(self.primary_bytes))?;
        let bytes = self.buffer(path, handle)?;
        charge.commit();
        self.primary_bytes = self.primary_bytes.max(length);
        self.primary = Some(AssetHandle::Bytes(bytes.clone()));
        Ok(bytes)
    }

    fn open_bounded(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<(AssetHandle, u64), ImportError> {
        let opened = io.open(path);
        self.check_cancelled()?;
        let handle = opened.map_err(|error| ImportError::asset(path, error))?;
        self.bound(path, handle)
    }

    fn bound(
        &self,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<(AssetHandle, u64), ImportError> {
        self.check_cancelled()?;
        let (length, handle) = match handle {
            AssetHandle::Bytes(bytes) => (bytes.len() as u64, AssetHandle::Bytes(bytes)),
            AssetHandle::Stream(mut stream) => {
                let length = stream.seek(SeekFrom::End(0));
                self.check_cancelled()?;
                let length = length.map_err(|error| ImportError::asset(path, error))?;
                let rewind = stream.rewind();
                self.check_cancelled()?;
                rewind.map_err(|error| ImportError::asset(path, error))?;
                let stream = BoundedStream {
                    stream,
                    length,
                    offset: 0,
                    importer_cancel: self.importer.cancellation.clone(),
                };
                (length, AssetHandle::Stream(Box::new(stream)))
            }
        };
        check_limit("file bytes", length, self.limits().max_file_bytes)?;
        Ok((handle, length))
    }

    fn reserve_bytes(&self, path: &AssetPath, length: u64) -> Result<ByteCharge<'_>, ImportError> {
        self.byte_budget
            .reserve("total bytes", length)
            .map_err(|error| ImportError::asset(path, error))
    }

    fn buffer(&self, path: &AssetPath, handle: AssetHandle) -> Result<SharedBytes, ImportError> {
        let mut stream = match handle {
            AssetHandle::Bytes(bytes) => return Ok(bytes),
            AssetHandle::Stream(stream) => stream,
        };
        let length = usize::try_from(stream.len_hint().expect("admitted stream has a length"))
            .map_err(|_| {
                ImportError::invalid_data("asset is too large to buffer on this target")
            })?;
        let mut bytes = Vec::new();
        while bytes.len() < length {
            self.check_cancelled()?;
            let start = bytes.len();
            let end = start.saturating_add(READ_CHUNK).min(length);
            if bytes.capacity() < end {
                let capacity = end.max(bytes.capacity().saturating_mul(2)).min(length);
                let additional = capacity - start;
                bytes
                    .try_reserve_exact(additional)
                    .map_err(|_| ImportErrorKind::Allocation {
                        resource: "asset bytes",
                        additional,
                    })?;
            }
            bytes.resize(end, 0);
            let read = stream.read_exact(&mut bytes[start..end]);
            self.check_cancelled()?;
            read.map_err(|error| ImportError::asset(path, error))?;
        }
        Ok(bytes.into())
    }
}

/// A shared byte budget with reservations that survive concurrent reads and roll back on failure.
pub(crate) struct ByteBudget {
    used: Mutex<u64>,
    maximum: u64,
}

impl ByteBudget {
    pub(crate) fn new(maximum: u64, used: u64) -> Self {
        Self {
            used: Mutex::new(used),
            maximum,
        }
    }

    fn used(&self) -> u64 {
        *self.used.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn reserve(
        &self,
        resource: &'static str,
        length: u64,
    ) -> Result<ByteCharge<'_>, IoError> {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let (actual, maximum) = match used.checked_add(length) {
            Some(total) => (total, self.maximum),
            None => (length, self.maximum - *used),
        };
        IoError::check_limit(resource, actual, maximum)?;
        *used += length;
        Ok(ByteCharge {
            budget: self,
            length,
        })
    }

    fn release(&self, length: u64) {
        if length != 0 {
            *self.used.lock().unwrap_or_else(PoisonError::into_inner) -= length;
        }
    }
}

#[must_use = "an uncommitted byte charge is rolled back on drop"]
pub(crate) struct ByteCharge<'a> {
    budget: &'a ByteBudget,
    length: u64,
}

impl ByteCharge<'_> {
    pub(crate) fn commit(mut self) {
        self.length = 0;
    }
}

impl Drop for ByteCharge<'_> {
    fn drop(&mut self) {
        self.budget.release(self.length);
    }
}

/// Keeps reads within the length admitted at open, including for files that grow.
struct BoundedStream {
    stream: Box<dyn AssetStream>,
    length: u64,
    offset: u64,
    importer_cancel: crate::CancellationToken,
}

impl Read for BoundedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.importer_cancel.is_cancelled() {
            return Err(io::Error::other("import cancelled"));
        }
        let allowed = self
            .length
            .saturating_sub(self.offset)
            .min(buffer.len() as u64)
            .min(READ_CHUNK as u64) as usize;
        if allowed == 0 {
            return Ok(0);
        }
        let count = self.stream.read(&mut buffer[..allowed])?;
        if count > allowed {
            return Err(io::Error::other(
                "asset stream returned an invalid byte count",
            ));
        }
        self.offset += count as u64;
        Ok(count)
    }
}

impl Seek for BoundedStream {
    fn seek(&mut self, at: SeekFrom) -> io::Result<u64> {
        if self.importer_cancel.is_cancelled() {
            return Err(io::Error::other("import cancelled"));
        }
        let absolute = match at {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.offset.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid asset seek offset"))?;
        self.offset = self.stream.seek(SeekFrom::Start(absolute))?;
        Ok(self.offset)
    }
}

impl AssetStream for BoundedStream {
    fn len_hint(&self) -> Option<u64> {
        Some(self.length)
    }
}
