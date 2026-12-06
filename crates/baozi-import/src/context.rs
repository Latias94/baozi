mod nested;
mod stream;

use baozi_core::{ProgressCounter, Scene, SharedBytes};
use std::collections::HashMap;
use std::fmt;
use std::io::SeekFrom;

#[cfg(feature = "archive")]
use crate::ZipAssetIo;
use crate::budget::{ByteReservation, SharedByteBudget};
use crate::control::check_cancelled;
use crate::io::check_directory_count;
use crate::observation::ObservationLedger;
use crate::options::{FormatOptions, ImportOption, ImportOptions};
use crate::util::alloc::{try_reserve_exact, try_reserve_map};
use crate::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, CancellationToken, Diagnostic, FormatInfo,
    FormatRegistry, ImageLoadPolicy, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    ImportReport, IoError, ProgressEvent, Severity, SourceLocation,
};

use stream::{BoundedStream, READ_CHUNK, buffer_stream, read_exact, seek_asset};

pub(crate) const PROBE_BYTES: usize = 4096;

/// Per-import resource access, diagnostics, options, and progress.
pub struct ImportContext<'a> {
    options: &'a ImportOptions,
    fallback_options: Option<&'a FormatOptions>,
    io: Option<&'a dyn AssetIo>,
    registry: Option<&'a FormatRegistry>,
    path: AssetPath,
    nest_depth: usize,
    active_paths: Vec<AssetPath>,
    primary: Option<AssetHandle>,
    primary_len: u64,
    primary_charge: u64,
    cache: HashMap<AssetPath, RelativeAsset>,
    files: usize,
    byte_budget: SharedByteBudget,
    diagnostics: Vec<Diagnostic>,
    max_dropped_severity: Option<Severity>,
    observations: ObservationLedger,
}

enum RelativeAsset {
    Streamed(u64),
    Buffered(SharedBytes),
    Failed(ImportError),
}

#[derive(Clone, Copy)]
enum RelativeAccess {
    Open,
    Read,
}

enum RelativeLoadError {
    Asset(ImportError),
    Rejected(ImportError),
}

impl From<ImportError> for RelativeLoadError {
    fn from(error: ImportError) -> Self {
        Self::Asset(error)
    }
}

impl RelativeLoadError {
    fn into_inner(self) -> ImportError {
        match self {
            Self::Asset(error) | Self::Rejected(error) => error,
        }
    }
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
        options: &'a ImportOptions,
        io: Option<&'a dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<Self, ImportError> {
        let mut context = Self {
            options,
            fallback_options: None,
            io,
            registry: None,
            path: path.clone(),
            nest_depth: 0,
            active_paths: Vec::new(),
            primary: None,
            primary_len: 0,
            primary_charge: 0,
            cache: HashMap::new(),
            files: 1,
            byte_budget: SharedByteBudget::new(options.limits().max_total_bytes),
            diagnostics: Vec::new(),
            max_dropped_severity: None,
            observations: ObservationLedger::default(),
        };
        let admitted = (|| {
            let (observation, _) = context.observe(path)?;
            let (handle, length) = context.bound(path, handle)?;
            let charge = context.reserve_bytes("total bytes", length)?;
            try_reserve_exact(&mut context.active_paths, 1, "nested asset paths")?;
            context.active_paths.push(path.clone());
            charge.commit();
            context
                .observations
                .record(observation, AssetObservation::loaded(length));
            Ok((handle, length))
        })();
        let (handle, length) = match admitted {
            Ok(value) => value,
            Err(error) => return Err(context.into_error(error, None)),
        };
        context.primary = Some(handle);
        context.primary_len = length;
        context.primary_charge = length;
        Ok(context)
    }

    pub(crate) fn set_host(
        &mut self,
        registry: &'a FormatRegistry,
        fallback_options: &'a FormatOptions,
    ) {
        self.registry = Some(registry);
        self.fallback_options = Some(fallback_options);
    }

    /// Returns the primary asset's path.
    pub fn source_path(&self) -> &AssetPath {
        &self.path
    }

    /// Returns the admitted primary asset length in bytes.
    pub fn primary_len(&self) -> u64 {
        self.primary_len
    }

    /// Clones the admitted primary bytes' shared handle, if the asset is in memory.
    pub fn primary_shared_bytes(&self) -> Option<SharedBytes> {
        match &self.primary {
            Some(AssetHandle::Bytes(bytes)) => Some(bytes.clone()),
            _ => None,
        }
    }

    /// Opens the admitted primary data at the start of the asset. Memory handles can be
    /// obtained repeatedly. Taking an unbuffered stream transfers it to the plugin.
    pub fn open_primary(&mut self) -> Result<AssetHandle, ImportError> {
        self.check_cancelled()?;
        match self.primary.as_mut() {
            Some(AssetHandle::Bytes(bytes)) => return Ok(AssetHandle::Bytes(bytes.clone())),
            Some(AssetHandle::Stream(stream)) => {
                seek_asset(stream.as_mut(), 0, &self.path, self.options.cancellation())?;
            }
            None => return Err(ImportErrorKind::StreamTaken.into()),
        }
        Ok(self.primary.take().expect("primary stream is present"))
    }

    /// Loads the entire primary asset and caches it as shared immutable bytes.
    /// An unbuffered stream reports the fraction read in the `read` stage.
    pub fn read_primary(&mut self) -> Result<SharedBytes, ImportError> {
        let handle = self.open_primary()?;
        let bytes = self
            .buffer(&self.path, handle, self.primary_len)
            .inspect_err(|error| {
                self.byte_budget
                    .release(std::mem::take(&mut self.primary_charge));
                if !matches!(error.kind(), ImportErrorKind::Cancelled) {
                    self.observations
                        .replace_status(&self.path, AssetObservation::from_error(error));
                }
            })?;
        self.primary = Some(AssetHandle::Bytes(bytes.clone()));
        self.observations
            .replace_status(&self.path, AssetObservation::loaded(bytes.len() as u64));
        Ok(bytes)
    }

    /// Reads a range from the admitted primary asset without taking the stream.
    /// Stream buffers grow in bounded read steps, and the range uses the existing admission charge.
    pub fn read_primary_range(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, ImportError> {
        let end = self.check_primary_range(offset, len)?;
        let cancellation = self.options.cancellation();
        match self.primary.as_mut().ok_or(ImportErrorKind::StreamTaken)? {
            AssetHandle::Bytes(bytes) => {
                let mut range = Vec::new();
                try_reserve_exact(&mut range, len, "asset bytes")?;
                range.extend_from_slice(&bytes[offset as usize..end as usize]);
                check_cancelled(cancellation)?;
                Ok(range)
            }
            AssetHandle::Stream(stream) => {
                seek_asset(stream.as_mut(), offset, &self.path, cancellation)?;
                buffer_stream(stream.as_mut(), len, &self.path, cancellation, |_| Ok(()))
            }
        }
    }

    /// Reads exactly `buffer.len()` bytes at `offset` without taking the primary stream or
    /// allocating a temporary buffer. A short read may leave part of `buffer` filled.
    pub fn read_primary_exact_at(
        &mut self,
        offset: u64,
        buffer: &mut [u8],
    ) -> Result<(), ImportError> {
        let end = self.check_primary_range(offset, buffer.len())?;
        let cancellation = self.options.cancellation();
        match self.primary.as_mut().ok_or(ImportErrorKind::StreamTaken)? {
            AssetHandle::Bytes(bytes) => {
                buffer.copy_from_slice(&bytes[offset as usize..end as usize]);
                check_cancelled(cancellation)
            }
            AssetHandle::Stream(stream) => {
                seek_asset(stream.as_mut(), offset, &self.path, cancellation)?;
                read_exact(stream.as_mut(), buffer, &self.path, cancellation)
            }
        }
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
            self.options.cancellation().clone(),
            self.budget(),
        )
    }

    /// Resolves a declared reference without opening it. Uses backend policy when available.
    /// Without a backend, local origins use lexical path resolution and URI origins use
    /// [`AssetPath::resolve_uri_same_origin`].
    pub fn resolve_reference(
        &self,
        origin: &AssetPath,
        reference: &str,
    ) -> Result<AssetPath, ImportError> {
        self.check_cancelled()?;
        let resolved = match self.io {
            Some(io) => io.resolve(origin, reference),
            None if origin.is_uri() => origin
                .resolve_uri_same_origin(reference)
                .map_err(Into::into),
            None => origin.resolve_from_file(reference).map_err(Into::into),
        };
        self.check_cancelled()?;
        resolved.map_err(|error| ImportError::reference(origin, reference, error))
    }

    /// Lists direct children of a directory in the configured asset backend.
    /// Pass a backend path, such as `AssetPath::new(".")` for a local namespace's root.
    /// Each listing is capped at [`ImportLimits::max_files`]. Its paths and list storage
    /// count toward the shared byte budget. Opening a listed asset admits its file and contents.
    pub fn list_dir(&self, dir: &AssetPath) -> Result<Vec<AssetPath>, ImportError> {
        self.check_cancelled()?;
        let io = self
            .io
            .ok_or_else(|| ImportError::asset(dir, IoError::NoBackend))?;
        let max_entries = self.limits().max_files;
        let listing = io.list_dir_bounded(dir, max_entries, &self.byte_budget, self.cancellation());
        self.check_cancelled()?;
        let children = listing.map_err(|error| ImportError::asset(dir, error))?;
        check_directory_count(children.len(), max_entries)
            .map_err(|error| ImportError::asset(dir, error))?;
        Ok(children)
    }

    /// Opens a declared sidecar, sharing cached bytes when available or returning a bounded stream.
    /// The file and its admitted byte length count toward the same budget as [`Self::read_relative`].
    /// Reopening a streamed path charges only growth past its previous largest admission.
    pub fn open_relative(
        &mut self,
        origin: &AssetPath,
        reference: &str,
    ) -> Result<(AssetPath, AssetHandle), ImportError> {
        self.relative(origin, reference, RelativeAccess::Open, |_, _| Ok(()))
    }

    /// Loads a reference relative to the asset that declared it and caches its bytes.
    /// Missing files do not consume the file budget, and their errors are cached while the
    /// cache has fewer than `max_files` entries. Limit and cancellation failures bypass admission.
    pub fn read_relative(
        &mut self,
        origin: &AssetPath,
        reference: &str,
    ) -> Result<(AssetPath, SharedBytes), ImportError> {
        self.read_relative_checked(origin, reference, |_, _| Ok(()))
    }

    /// Checks an opened asset and its exact length before buffering and charging its bytes.
    /// Cached bytes are also checked. A failed check leaves the file and byte quotas unchanged.
    pub fn read_relative_checked(
        &mut self,
        origin: &AssetPath,
        reference: &str,
        check: impl FnOnce(&AssetHandle, u64) -> Result<(), ImportError>,
    ) -> Result<(AssetPath, SharedBytes), ImportError> {
        let (path, handle) = self.relative(origin, reference, RelativeAccess::Read, check)?;
        let AssetHandle::Bytes(bytes) = handle else {
            unreachable!("buffered access returns bytes");
        };
        Ok((path, bytes))
    }

    /// Returns the resource limits for this import.
    pub fn limits(&self) -> &ImportLimits {
        self.options.limits()
    }

    /// Returns the validation and recovery mode for this import.
    pub fn mode(&self) -> ImportMode {
        self.options.mode()
    }

    /// Returns the selected policy for loading authored images.
    pub fn image_load_policy(&self) -> ImageLoadPolicy {
        self.options.image_load_policy()
    }

    /// Returns a typed format option, preferring the current operation's options.
    pub fn option<T: ImportOption>(&self) -> Option<&T> {
        self.options
            .option()
            .or_else(|| self.fallback_options?.get())
    }

    /// Borrows the host-owned native worker pool, if configured for this import.
    ///
    /// Returns `None` on a worker of another Rayon pool to avoid running its queued
    /// work during a blocking handoff. Reserve bounded work and visit results in
    /// source order on the calling thread.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn thread_pool(&self) -> Option<&'a rayon::ThreadPool> {
        self.options.thread_pool().filter(|pool| {
            rayon::current_thread_index().is_none() || pool.current_thread_index().is_some()
        })
    }

    /// Records a diagnostic if the import has room for more diagnostics.
    pub fn warn(&mut self, diagnostic: Diagnostic) {
        if self.diagnostics.len() < self.limits().max_diagnostics {
            self.diagnostics.push(diagnostic);
        } else {
            self.record_dropped_diagnostic(diagnostic.severity);
        }
    }

    /// Records the severity of a diagnostic omitted by a plugin's diagnostic limit.
    pub fn record_dropped_diagnostic(&mut self, severity: Severity) {
        self.max_dropped_severity = self.max_dropped_severity.max(Some(severity));
    }

    /// Records that a previously accessed asset could not be decoded.
    ///
    /// A plugin that recovers from malformed sidecar data should call this with the path returned
    /// by [`Self::read_relative`] or [`Self::open_relative`]. A later successful access can replace
    /// the failure. Paths not already in the import's observation ledger are ignored.
    pub fn mark_asset_failed(&mut self, path: &AssetPath) {
        self.observations
            .replace_status(path, AssetObservation::Failed);
    }

    /// Reports a recoverable format issue as invalid data in Strict mode or a warning in Lenient mode.
    pub fn recover(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        location: Option<SourceLocation>,
    ) -> Result<(), ImportError> {
        self.check_cancelled()?;
        match self.mode() {
            ImportMode::Strict => Err(ImportErrorKind::InvalidData {
                message: message.into(),
                location,
            }
            .into()),
            ImportMode::Lenient => {
                let mut diagnostic = Diagnostic::warning(code, message);
                diagnostic.location = location;
                self.warn(diagnostic);
                Ok(())
            }
        }
    }

    /// Borrows the active import's cooperative cancellation token.
    pub fn cancellation(&self) -> &CancellationToken {
        self.options.cancellation()
    }

    /// Returns a cancellation error if the caller has requested cancellation.
    pub fn check_cancelled(&self) -> Result<(), ImportError> {
        check_cancelled(self.cancellation())
    }

    /// Clones the shared byte ledger used for resources and decoded allocations.
    pub fn budget(&self) -> SharedByteBudget {
        self.byte_budget.clone()
    }

    /// Reserves bytes from the import's total limit after checking cancellation.
    /// Dropping the reservation before committing returns its bytes to the budget.
    pub fn reserve_bytes(
        &self,
        resource: &'static str,
        length: u64,
    ) -> Result<ByteReservation, ImportError> {
        self.check_cancelled()?;
        self.byte_budget.reserve(resource, length)
    }

    /// Accounts for a decoded embedded payload that does not pass through the IO backend.
    pub fn charge_embedded_bytes(&mut self, length: u64) -> Result<(), ImportError> {
        self.check_cancelled()?;
        ImportLimits::check_bytes("embedded bytes", length, self.limits().max_file_bytes)?;
        self.reserve_bytes("total bytes", length)?.commit();
        Ok(())
    }

    /// Reports a stage update and checks cancellation before and after the callback.
    pub fn report_progress(&self, stage: &str, fraction: Option<f32>) -> Result<(), ImportError> {
        self.report_asset_progress(&self.path, stage, fraction)
    }

    /// Reports progress for an identified asset being processed by this import, such as a
    /// referenced layer. Checks cancellation before and after the callback.
    pub fn report_asset_progress(
        &self,
        path: &AssetPath,
        stage: &str,
        fraction: Option<f32>,
    ) -> Result<(), ImportError> {
        self.check_cancelled()?;
        if let Some(callback) = self.options.progress() {
            callback(ProgressEvent::new(stage, fraction, path));
        }
        self.check_cancelled()
    }

    pub(crate) fn header<'b>(
        &'b mut self,
        buffer: &'b mut [u8; PROBE_BYTES],
    ) -> Result<&'b [u8], ImportError> {
        self.check_cancelled()?;
        let size = self.primary_len.min(PROBE_BYTES as u64) as usize;
        match self
            .primary
            .as_mut()
            .expect("primary handle has been admitted")
        {
            AssetHandle::Bytes(bytes) => Ok(&bytes[..size]),
            AssetHandle::Stream(stream) => {
                read_exact(
                    stream.as_mut(),
                    &mut buffer[..size],
                    &self.path,
                    self.options.cancellation(),
                )?;
                Ok(&buffer[..size])
            }
        }
    }

    pub(crate) fn into_report(self, scene: Scene, format: FormatInfo) -> ImportReport {
        ImportReport {
            scene,
            format,
            diagnostics: self.diagnostics,
            observed_assets: self.observations.finish(),
            max_dropped_severity: self.max_dropped_severity,
        }
    }

    pub(crate) fn into_error(
        mut self,
        error: ImportError,
        format: Option<FormatInfo>,
    ) -> ImportError {
        self.record_error(&error);
        error.with_import_context(
            format,
            Some(self.path),
            self.observations.finish(),
            self.diagnostics,
        )
    }

    fn record_error(&mut self, error: &ImportError) {
        if matches!(
            error.kind(),
            ImportErrorKind::Asset { .. } | ImportErrorKind::InvalidData { .. }
        ) {
            let path = error.asset_path().unwrap_or(&self.path);
            if path == &self.path || !error.preserves_nested_observation(path) {
                self.observations
                    .replace_status(path, AssetObservation::from_error(error));
            }
        }
    }

    fn observe(&mut self, path: &AssetPath) -> Result<(usize, bool), ImportError> {
        self.observations
            .begin(path, self.options.limits().max_asset_observation_bytes)
            .map_err(|error| error.with_asset_path(path.clone()))
    }

    fn check_primary_range(&self, offset: u64, len: usize) -> Result<u64, ImportError> {
        self.check_cancelled()?;
        let end = offset.checked_add(len as u64);
        if let Some(end) = end.filter(|&end| end <= self.primary_len) {
            return Ok(end);
        }
        let remaining = self.primary_len.saturating_sub(offset);
        let mut location = SourceLocation::new(self.path.clone());
        if let Ok(offset) = usize::try_from(offset) {
            location = location.with_byte_span(offset..offset.saturating_add(len));
        }
        Err(ImportError::invalid_at(
            format!("cannot read {len} bytes at offset {offset} ({remaining} bytes remaining)"),
            location,
        ))
    }

    fn relative(
        &mut self,
        origin: &AssetPath,
        reference: &str,
        access: RelativeAccess,
        check: impl FnOnce(&AssetHandle, u64) -> Result<(), ImportError>,
    ) -> Result<(AssetPath, AssetHandle), ImportError> {
        self.check_cancelled()?;
        let path = self.resolve_reference(origin, reference)?;
        let (observation, _) = self.observe(&path)?;
        let io = self.io.ok_or_else(|| {
            ImportError::reference(origin, reference, IoError::NoBackend)
                .with_asset_path(path.clone())
        })?;
        if path == self.path {
            let handle = self.relative_primary(io, &path, access, check)?;
            self.observations
                .record(observation, AssetObservation::loaded(self.primary_len));
            return Ok((path, handle));
        }

        let admitted = match self.cache.get(&path) {
            Some(RelativeAsset::Buffered(bytes)) => {
                let handle = AssetHandle::Bytes(bytes.clone());
                let length = bytes.len() as u64;
                check(&handle, length).map_err(|error| error.with_asset_path(path.clone()))?;
                self.check_cancelled()?;
                self.observations
                    .record(observation, AssetObservation::loaded(length));
                return Ok((path, handle));
            }
            Some(RelativeAsset::Failed(error)) => return Err(error.clone()),
            Some(RelativeAsset::Streamed(length)) => Some(*length),
            None => None,
        };
        let files = if admitted.is_some() {
            self.files
        } else {
            let files = self.next_file_count(&path)?;
            try_reserve_map(&mut self.cache, 1, "asset cache")?;
            files
        };
        let accounted = admitted.unwrap_or(0);
        match self.load_asset(io, &path, accounted, access, check) {
            Ok((handle, length)) => {
                if admitted.is_none() {
                    self.files = files;
                }
                self.observations
                    .record(observation, AssetObservation::loaded(length));
                let entry = match &handle {
                    AssetHandle::Bytes(bytes) => RelativeAsset::Buffered(bytes.clone()),
                    AssetHandle::Stream(_) => RelativeAsset::Streamed(accounted.max(length)),
                };
                self.cache.insert(path.clone(), entry);
                Ok((path, handle))
            }
            Err(RelativeLoadError::Rejected(error)) => Err(error.with_asset_path(path)),
            Err(RelativeLoadError::Asset(error)) => {
                self.observations
                    .record(observation, AssetObservation::from_error(&error));
                if matches!(
                    error.kind(),
                    ImportErrorKind::LimitExceeded { .. } | ImportErrorKind::Cancelled
                ) {
                    return Err(error.with_asset_path(path));
                }
                let missing = error.is_not_found();
                if !missing {
                    self.files = files;
                }
                if !missing || admitted.is_some() || self.cache.len() < self.limits().max_files {
                    self.cache
                        .insert(path, RelativeAsset::Failed(error.clone()));
                }
                Err(error)
            }
        }
    }

    fn next_file_count(&self, path: &AssetPath) -> Result<usize, ImportError> {
        let maximum = self.limits().max_files;
        self.files
            .checked_add(1)
            .filter(|&files| files <= maximum)
            .ok_or_else(|| {
                ImportError::limit_exceeded(
                    "files",
                    (self.files as u64).saturating_add(1),
                    maximum as u64,
                )
                .with_asset_path(path.clone())
            })
    }

    fn relative_primary(
        &mut self,
        io: &dyn AssetIo,
        path: &AssetPath,
        access: RelativeAccess,
        check: impl FnOnce(&AssetHandle, u64) -> Result<(), ImportError>,
    ) -> Result<AssetHandle, ImportError> {
        if let Some(primary) = &self.primary {
            check(primary, self.primary_len)?;
            return match access {
                RelativeAccess::Open => self.open_primary(),
                RelativeAccess::Read => self.read_primary().map(AssetHandle::Bytes),
            };
        }
        let (handle, length) = self
            .load_asset(io, path, self.primary_charge, access, check)
            .map_err(RelativeLoadError::into_inner)?;
        self.primary_len = length;
        self.primary_charge = self.primary_charge.max(length);
        if let AssetHandle::Bytes(bytes) = &handle {
            self.primary = Some(AssetHandle::Bytes(bytes.clone()));
        }
        Ok(handle)
    }

    fn load_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        accounted: u64,
        access: RelativeAccess,
        check: impl FnOnce(&AssetHandle, u64) -> Result<(), ImportError>,
    ) -> Result<(AssetHandle, u64), RelativeLoadError> {
        let opened = io.open(path);
        self.check_cancelled()?;
        let handle = opened.map_err(|error| ImportError::asset(path, error))?;
        let (handle, length) = self.bound(path, handle)?;
        check(&handle, length).map_err(RelativeLoadError::Rejected)?;
        let charge = self.reserve_bytes("total bytes", length.saturating_sub(accounted))?;
        let handle = match access {
            RelativeAccess::Open => handle,
            RelativeAccess::Read => AssetHandle::Bytes(self.buffer(path, handle, length)?),
        };
        self.check_cancelled()?;
        charge.commit();
        Ok((handle, length))
    }

    fn bound(
        &self,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<(AssetHandle, u64), ImportError> {
        self.check_cancelled()?;
        let maximum = self.limits().max_file_bytes;
        match handle {
            AssetHandle::Bytes(bytes) => {
                let length = bytes.len() as u64;
                ImportLimits::check_bytes("file bytes", length, maximum)?;
                Ok((AssetHandle::Bytes(bytes), length))
            }
            AssetHandle::Stream(mut stream) => {
                let measured = stream.seek(SeekFrom::End(0));
                let cancellation = self.options.cancellation();
                check_cancelled(cancellation)?;
                let length = measured.map_err(|error| ImportError::asset(path, error))?;
                ImportLimits::check_bytes("file bytes", length, maximum)?;
                seek_asset(stream.as_mut(), 0, path, cancellation)?;
                let stream = BoundedStream::new(stream, length, cancellation.clone());
                Ok((AssetHandle::Stream(Box::new(stream)), length))
            }
        }
    }

    fn buffer(
        &self,
        path: &AssetPath,
        handle: AssetHandle,
        length: u64,
    ) -> Result<SharedBytes, ImportError> {
        let mut stream = match handle {
            AssetHandle::Bytes(bytes) => return Ok(bytes),
            AssetHandle::Stream(stream) => stream,
        };
        let length = usize::try_from(length).map_err(|_| {
            ImportError::invalid_data("asset is too large to buffer on this target")
        })?;
        let mut progress = (path == &self.path && self.options.progress().is_some())
            .then(|| ProgressCounter::new(length as u64, READ_CHUNK as u64, 50));
        buffer_stream(stream.as_mut(), length, path, self.cancellation(), |read| {
            if let Some(fraction) = progress
                .as_mut()
                .and_then(|progress| progress.advance(read as u64))
            {
                self.report_progress("read", Some(fraction))?;
            }
            Ok(())
        })
        .map(Into::into)
    }
}
