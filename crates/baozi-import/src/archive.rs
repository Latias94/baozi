use baozi_core::SharedBytes;
use std::collections::{HashMap, hash_map::Entry};
use std::fmt;
use std::io::{self, Cursor, Read, SeekFrom};
use std::mem::size_of;
use std::num::NonZeroU64;
use std::sync::{Condvar, Mutex};

use flate2::read::DeflateDecoder;
use rawzip::{
    CompressionMethod, CreatorSystem, ReaderAt, ZipArchive, ZipArchiveEntryWayfinder,
    ZipFileHeaderRecord, ZipLocator,
};

use crate::budget::SharedByteBudget;
use crate::io::{check_cancelled, list_indexed_dir};
use crate::util::alloc::{try_reserve_exact, try_reserve_map};
use crate::{
    AssetHandle, AssetIo, AssetPath, AssetStream, CancellationToken, ImportError, ImportErrorKind,
    ImportLimits, IoError, PathError,
};

/// A read-only namespace over a ZIP archive, without access to the host filesystem.
///
/// Names are UTF-8, normalized as relative [`AssetPath`]s, and compared case-sensitively.
/// Invalid UTF-8 and duplicate normalized names are rejected instead of being remapped.
/// Only unencrypted Stored and Deflate entries are supported.
/// Directory listings include explicit directory records and infer directories from descendants.
///
/// The backing length counts toward both the file and total byte limits. The total also
/// includes the index, cached decoded files and listings made with [`AssetIo::list_dir`]. When opened through
/// [`ImportContext::open_primary_zip`](crate::ImportContext::open_primary_zip), the adapter
/// shares the import's total budget.
pub struct ZipAssetIo {
    archive: ZipArchive<ArchiveSource>,
    index: HashMap<AssetPath, ArchiveEntry>,
    _index_bytes: crate::ByteReservation,
    budget: SharedByteBudget,
    max_entry_bytes: u64,
}

impl fmt::Debug for ZipAssetIo {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ZipAssetIo")
            .field("entry_count", &self.index.len())
            .finish_non_exhaustive()
    }
}

enum ArchiveEntry {
    Directory,
    File {
        wayfinder: ZipArchiveEntryWayfinder,
        method: CompressionMethod,
        cache: EntryCache,
    },
}

// A failed read returns the entry to Empty. Only readers of the same member
// wait for verification, and the decoder never holds the state lock.
#[derive(Default)]
struct EntryCache {
    state: Mutex<CacheState>,
    changed: Condvar,
}

#[derive(Default)]
enum CacheState {
    #[default]
    Empty,
    Loading,
    Ready(SharedBytes),
}

impl EntryCache {
    fn get_or_read(
        &self,
        cancellation: &CancellationToken,
        read: impl FnOnce() -> Result<SharedBytes, IoError>,
    ) -> Result<SharedBytes, IoError> {
        let poisoned = |_| io::Error::other("ZIP entry cache lock poisoned");
        let mut state = self.state.lock().map_err(poisoned)?;
        loop {
            check_cancelled(cancellation)?;
            match &*state {
                CacheState::Ready(bytes) => return Ok(bytes.clone()),
                CacheState::Empty => break,
                CacheState::Loading => {
                    let (guard, _) = self
                        .changed
                        .wait_timeout(state, std::time::Duration::from_millis(25))
                        .map_err(|_| io::Error::other("ZIP entry cache lock poisoned"))?;
                    state = guard;
                }
            }
        }
        *state = CacheState::Loading;
        drop(state);
        let mut load = PendingRead {
            cache: self,
            result: CacheState::Empty,
        };
        let bytes = read()?;
        load.result = CacheState::Ready(bytes.clone());
        Ok(bytes)
    }
}

// Wake waiters even if a caller-provided stream unwinds during the read.
struct PendingRead<'a> {
    cache: &'a EntryCache,
    result: CacheState,
}

impl Drop for PendingRead<'_> {
    fn drop(&mut self) {
        let mut state = self
            .cache
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *state = std::mem::take(&mut self.result);
        self.cache.changed.notify_all();
    }
}

fn index_entry_bytes(path: &str) -> u64 {
    (size_of::<(AssetPath, ArchiveEntry)>() + path.len()) as u64
}

struct StoredMember {
    header_offset: u64,
    data_end: u64,
    descriptor: Option<(u32, u64)>,
}

impl ZipAssetIo {
    /// Indexes an opened archive. A stream is read in place and must keep its contents
    /// stable for the lifetime of the adapter.
    pub fn from_handle(handle: AssetHandle, limits: &ImportLimits) -> Result<Self, ImportError> {
        Self::from_handle_with_cancellation(handle, limits, CancellationToken::new())
    }

    /// Indexes an archive while reusing the supplied backing allocation.
    pub fn from_bytes(bytes: SharedBytes, limits: &ImportLimits) -> Result<Self, ImportError> {
        Self::from_handle(AssetHandle::Bytes(bytes), limits)
    }

    /// Indexes an opened archive with cooperative cancellation during indexing and entry reads.
    pub fn from_handle_with_cancellation(
        handle: AssetHandle,
        limits: &ImportLimits,
        cancellation: CancellationToken,
    ) -> Result<Self, ImportError> {
        Self::index(handle, limits, cancellation, None)
    }

    /// Indexes shared backing bytes and uses `cancellation` for subsequent entry reads.
    pub fn from_bytes_with_cancellation(
        bytes: SharedBytes,
        limits: &ImportLimits,
        cancellation: CancellationToken,
    ) -> Result<Self, ImportError> {
        Self::from_handle_with_cancellation(AssetHandle::Bytes(bytes), limits, cancellation)
    }

    /// Returns normalized file paths in unspecified order. Directory records count
    /// toward archive admission and name uniqueness, but are not openable assets.
    pub fn entries(&self) -> impl Iterator<Item = &AssetPath> {
        self.index
            .iter()
            .filter_map(|(path, entry)| matches!(entry, ArchiveEntry::File { .. }).then_some(path))
    }

    /// Returns a file's declared uncompressed size for admission checks.
    ///
    /// The actual size and checksum are verified when the file is opened.
    pub fn entry_size(&self, path: &AssetPath) -> Option<u64> {
        match self.index.get(path)? {
            ArchiveEntry::Directory => None,
            ArchiveEntry::File { wayfinder, .. } => Some(wayfinder.uncompressed_size_hint()),
        }
    }

    /// Validates an unencrypted Stored ZIP and returns its first file in physical order.
    /// Each file's data offset must be a multiple of `alignment` from the start of the ZIP.
    /// Directory records are checked and skipped when selecting the root.
    ///
    /// The local records must cover the data area from offset zero to the central directory.
    /// Header fields and any data descriptors must agree with the central directory. This
    /// checks the archive layout without opening its files. Payload checksums are verified
    /// by [`AssetIo::open`] when an entry is read.
    pub fn aligned_stored_root(&self, alignment: NonZeroU64) -> Result<&AssetPath, ImportError> {
        let source = self.archive.get_ref();
        let cancellation = &source.cancellation;
        crate::control::check_cancelled(cancellation)?;
        let directory_offset = self.archive.directory_offset();
        let directory_capacity = self
            .archive
            .eocd_offset()
            .saturating_sub(directory_offset)
            .min(rawzip::MAX_CENTRAL_DIRECTORY_RECORD_SIZE as u64);
        // Two u16 lengths bound the name and extra fields in a local header.
        let local_capacity = directory_offset.min(2 * u64::from(u16::MAX));
        let member_capacity = (self.index.len() as u64)
            .checked_mul(size_of::<StoredMember>() as u64)
            .ok_or_else(|| invalid_archive("member storage size overflow"))?;
        let scratch_capacity = directory_capacity + local_capacity;
        let _scratch_charge = self
            .budget
            .reserve("ZIP layout scratch bytes", scratch_capacity)?;
        let _member_charge = self
            .budget
            .reserve("ZIP layout member bytes", member_capacity)?;
        let mut scratch = Vec::new();
        try_reserve_exact(
            &mut scratch,
            scratch_capacity as usize,
            "ZIP layout scratch",
        )?;
        scratch.resize(scratch_capacity as usize, 0);
        let (directory_scratch, local_scratch) = scratch.split_at_mut(directory_capacity as usize);
        let mut members = Vec::new();
        try_reserve_exact(&mut members, self.index.len(), "ZIP layout members")?;

        let mut root = None;
        let mut records = self.archive.entries(directory_scratch);
        for _ in 0..self.index.len() {
            let record = source
                .checked_read(records.next_entry())?
                .ok_or_else(|| invalid_archive("central directory entry count does not match"))?;
            let name = record.file_path();
            let name = std::str::from_utf8(name.as_ref())
                .map_err(|_| invalid_archive("entry name is not UTF-8"))?;
            let directory = is_directory(&record, name)?;
            let member = self.stored_member(&record, local_scratch, directory, alignment)?;
            if !directory && root.is_none_or(|(offset, _)| member.header_offset < offset) {
                root = Some((member.header_offset, record.wayfinder()));
            }
            members.push(member);
        }
        if source.checked_read(records.next_entry())?.is_some() {
            return Err(invalid_archive(
                "central directory entry count does not match",
            ));
        }
        let (_, root) = root.ok_or_else(|| invalid_archive("archive contains no files"))?;

        members.sort_unstable_by_key(|member| member.header_offset);
        let next_offsets = members
            .iter()
            .skip(1)
            .map(|member| member.header_offset)
            .chain(std::iter::once(directory_offset));
        if members[0].header_offset != 0 {
            return Err(invalid_archive(
                "first local entry does not start at offset zero",
            ));
        }
        for (member, next_offset) in members.iter().zip(next_offsets) {
            crate::control::check_cancelled(cancellation)?;
            if member.data_end > next_offset {
                return Err(invalid_archive("overlapping local entries"));
            }
            if let Some((crc, size)) = member.descriptor {
                source.check_data_descriptor(member.data_end, next_offset, crc, size)?;
            } else if member.data_end != next_offset {
                return Err(invalid_archive("unindexed bytes in the ZIP data area"));
            }
        }

        for (path, entry) in &self.index {
            crate::control::check_cancelled(cancellation)?;
            if matches!(entry, ArchiveEntry::File { wayfinder, .. } if *wayfinder == root) {
                return Ok(path);
            }
        }
        Err(invalid_archive("first file is missing from the ZIP index"))
    }

    fn stored_member(
        &self,
        record: &ZipFileHeaderRecord<'_>,
        scratch: &mut [u8],
        directory: bool,
        alignment: NonZeroU64,
    ) -> Result<StoredMember, ImportError> {
        let size = record.compressed_size_hint();
        let crc = record.crc32();
        if record.compression_method() != CompressionMethod::STORE {
            return Err(invalid_archive(
                "aligned ZIP entries must use Stored compression",
            ));
        }
        if size != record.uncompressed_size_hint() {
            return Err(invalid_archive("stored ZIP entry sizes do not match"));
        }
        if directory && (size != 0 || crc != 0) {
            return Err(invalid_archive("directory entry has file data"));
        }

        let source = self.archive.get_ref();
        let entry = source.checked_read(self.archive.get_entry(record.wayfinder()))?;
        let (data_start, data_end) = entry.compressed_data_range();
        if data_end > self.archive.directory_offset() {
            return Err(invalid_archive(
                "entry data extends beyond the ZIP data area",
            ));
        }
        if !directory && data_start % alignment != 0 {
            return Err(invalid_archive(format_args!(
                "file data offset {data_start} is not aligned to {alignment} bytes"
            )));
        }
        let local = source.checked_read(entry.local_header(scratch))?;
        if local.file_path().as_ref() != record.file_path().as_ref()
            || local.flags() != record.flags()
            || local.compression_method() != record.compression_method()
        {
            return Err(invalid_archive("local and central entry headers disagree"));
        }
        let descriptor = record.flags().has_data_descriptor().then_some((crc, size));
        let local_fields = (
            local.crc32(),
            local.compressed_size_hint(),
            local.uncompressed_size_hint(),
        );
        if local_fields != (crc, size, size) && !(descriptor.is_some() && local_fields == (0, 0, 0))
        {
            return Err(invalid_archive(
                "local and central entry sizes or CRC disagree",
            ));
        }
        Ok(StoredMember {
            header_offset: record.local_header_offset(),
            data_end,
            descriptor,
        })
    }

    /// Indexes an archive whose backing bytes have already been charged to `budget`.
    /// Decoded entries share that budget and are charged once when verified and cached.
    /// An opened primary or relative handle from an import context is already charged.
    pub fn with_budget(
        handle: AssetHandle,
        limits: &ImportLimits,
        cancellation: CancellationToken,
        budget: SharedByteBudget,
    ) -> Result<Self, ImportError> {
        Self::index(handle, limits, cancellation, Some(budget))
    }

    fn index(
        handle: AssetHandle,
        limits: &ImportLimits,
        cancellation: CancellationToken,
        import_budget: Option<SharedByteBudget>,
    ) -> Result<Self, ImportError> {
        crate::control::check_cancelled(&cancellation)?;
        let mut stream: Box<dyn AssetStream> = match handle {
            AssetHandle::Bytes(bytes) => Box::new(Cursor::new(bytes)),
            AssetHandle::Stream(stream) => stream,
        };
        let length = stream.seek(SeekFrom::End(0));
        crate::control::check_cancelled(&cancellation)?;
        let length = length.map_err(|error| ImportErrorKind::Processing(Box::new(error)))?;
        ImportLimits::check_bytes("ZIP archive bytes", length, limits.max_file_bytes)?;
        let budget = match import_budget {
            Some(budget) => budget,
            None => {
                let budget = SharedByteBudget::new(limits.max_total_bytes);
                budget.reserve("ZIP total bytes", length)?.commit();
                budget
            }
        };

        let scratch_size =
            length.clamp(128, rawzip::MAX_CENTRAL_DIRECTORY_RECORD_SIZE as u64) as usize;
        let mut scratch = Vec::new();
        try_reserve_exact(&mut scratch, scratch_size, "ZIP directory scratch bytes")?;
        scratch.resize(scratch_size, 0);
        let source = ArchiveSource {
            stream: Mutex::new(stream),
            length,
            cancellation: cancellation.clone(),
        };
        let archive = ZipLocator::new().locate_in_reader(source, &mut scratch, length);
        crate::control::check_cancelled(&cancellation)?;
        let archive = archive.map_err(|(_, error)| invalid_archive(error))?;

        let mut index_bytes = budget.reserve("ZIP index bytes", 0)?;
        let mut index = HashMap::new();
        let mut records = archive.entries(&mut scratch);
        loop {
            let record = records.next_entry();
            crate::control::check_cancelled(&cancellation)?;
            let Some(record) = record.map_err(invalid_archive)? else {
                break;
            };
            ImportLimits::check_count(
                "ZIP entries",
                index.len().saturating_add(1),
                limits.max_files,
            )?;
            let raw_path = record.file_path();
            let name = std::str::from_utf8(raw_path.as_ref())
                .map_err(|_| invalid_archive("entry name is not UTF-8"))?;
            let path = relative_path(name).map_err(invalid_archive)?;

            let flags = record.flags();
            if flags.is_encrypted() || flags.has_strong_encryption() || flags.is_masked() {
                return Err(invalid_archive("encrypted entries are unsupported"));
            }
            let method = record.compression_method();
            if !matches!(
                method,
                CompressionMethod::STORE | CompressionMethod::DEFLATE
            ) {
                return Err(invalid_archive("unsupported compression method"));
            }
            if record.local_header_offset() >= archive.directory_offset() {
                return Err(invalid_archive("entry header is outside the ZIP data area"));
            }
            let entry = if is_directory(&record, name)? {
                ArchiveEntry::Directory
            } else {
                ArchiveEntry::File {
                    wayfinder: record.wayfinder(),
                    method,
                    cache: EntryCache::default(),
                }
            };
            index_bytes.reserve_more("ZIP index bytes", index_entry_bytes(path.as_str()))?;
            try_reserve_map(&mut index, 1, "ZIP index entries")?;
            match index.entry(path) {
                Entry::Vacant(slot) => {
                    slot.insert(entry);
                }
                Entry::Occupied(_) => {
                    return Err(invalid_archive("duplicate normalized entry name"));
                }
            }
        }
        if index.len() as u64 != archive.entries_hint() {
            return Err(invalid_archive(
                "central directory entry count does not match",
            ));
        }
        Ok(Self {
            archive,
            index,
            _index_bytes: index_bytes,
            budget,
            max_entry_bytes: limits.max_file_bytes.min(isize::MAX as u64),
        })
    }
}

impl AssetIo for ZipAssetIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        let cancellation = &self.archive.get_ref().cancellation;
        check_cancelled(cancellation)?;
        let (wayfinder, method, cache) = match self.index.get(path) {
            Some(ArchiveEntry::File {
                wayfinder,
                method,
                cache,
            }) => (*wayfinder, *method, cache),
            Some(ArchiveEntry::Directory) => return Err(IoError::UnsupportedPath),
            None => return Err(io::Error::from(io::ErrorKind::NotFound).into()),
        };
        cache
            .get_or_read(cancellation, || {
                let declared = wayfinder.uncompressed_size_hint();
                IoError::check_limit("ZIP entry bytes", declared, self.max_entry_bytes)?;
                let charge = self.budget.reserve_io("ZIP total bytes", declared)?;
                let ceiling = declared as usize;
                let entry = self.archive.get_entry(wayfinder);
                check_cancelled(cancellation)?;
                let entry =
                    entry.map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                if entry.compressed_data_range().1 > self.archive.directory_offset() {
                    return Err(
                        invalid_entry("ZIP entry data extends beyond the ZIP data area").into(),
                    );
                }
                let source = entry.reader();
                let compressed = wayfinder.compressed_size_hint();
                let bytes = if method == CompressionMethod::STORE {
                    if compressed != declared {
                        return Err(invalid_entry("stored ZIP entry sizes do not match").into());
                    }
                    read_bounded(entry.verifying_reader(source), ceiling, cancellation)?
                } else {
                    let mut verified = entry.verifying_reader(DeflateDecoder::new(source));
                    let bytes = read_bounded(&mut verified, ceiling, cancellation)?;
                    if verified.into_inner().total_in() != compressed {
                        return Err(invalid_entry(
                            "deflated ZIP entry did not consume its compressed data",
                        )
                        .into());
                    }
                    bytes
                };

                let bytes: SharedBytes = bytes.into();
                check_cancelled(cancellation)?;
                charge.commit();
                Ok(bytes)
            })
            .map(AssetHandle::Bytes)
    }

    fn exists(&self, path: &AssetPath) -> bool {
        self.entry_size(path).is_some()
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        validate_relative(origin.as_str())?;
        validate_relative(reference)?;
        origin
            .resolve_from_file(reference)
            .map_err(|error| match error {
                PathError::Escape => IoError::OutsideRoot,
                error => error.into(),
            })
    }

    fn check_resolved_reference(
        &self,
        origin: &AssetPath,
        path: &AssetPath,
    ) -> Result<(), IoError> {
        validate_relative(origin.as_str())?;
        validate_relative(path.as_str())
    }

    fn list_dir(&self, dir: &AssetPath) -> Result<Vec<AssetPath>, IoError> {
        self.list_dir_bounded(
            dir,
            usize::MAX,
            &self.budget,
            &self.archive.get_ref().cancellation,
        )
    }

    fn list_dir_bounded(
        &self,
        dir: &AssetPath,
        max_entries: usize,
        budget: &SharedByteBudget,
        cancellation: &CancellationToken,
    ) -> Result<Vec<AssetPath>, IoError> {
        let archive_cancellation = &self.archive.get_ref().cancellation;
        let checkpoint = || {
            check_cancelled(cancellation)?;
            check_cancelled(archive_cancellation)
        };
        checkpoint()?;
        validate_relative(dir.as_str())?;
        let explicit_directory = matches!(self.index.get(dir), Some(ArchiveEntry::Directory));
        list_indexed_dir(
            self.index.keys(),
            dir,
            explicit_directory,
            max_entries,
            budget,
            checkpoint,
        )
    }
}

struct ArchiveSource {
    stream: Mutex<Box<dyn AssetStream>>,
    length: u64,
    cancellation: CancellationToken,
}

impl ArchiveSource {
    fn checked_read<T>(&self, result: Result<T, impl fmt::Display>) -> Result<T, ImportError> {
        crate::control::check_cancelled(&self.cancellation)?;
        result.map_err(invalid_archive)
    }

    fn check_data_descriptor(
        &self,
        start: u64,
        end: u64,
        crc: u32,
        size: u64,
    ) -> Result<(), ImportError> {
        // The next record bounds the descriptor and disambiguates both its optional
        // signature and its 32-bit or ZIP64 size fields.
        let mut descriptor = [0; 24];
        let length = match end - start {
            length @ (12 | 16 | 20 | 24) => length as usize,
            _ => return Err(invalid_archive("invalid data descriptor extent")),
        };
        self.checked_read(self.read_exact_at(&mut descriptor[..length], start))?;
        let mut bytes = &descriptor[..length];
        if matches!(length, 16 | 24) {
            bytes = bytes
                .strip_prefix(b"PK\x07\x08")
                .ok_or_else(|| invalid_archive("invalid data descriptor signature"))?;
        }
        let width = (bytes.len() - 4) / 2;
        let size_bytes = size.to_le_bytes();
        if bytes[..4] != crc.to_le_bytes()
            || (width == 4 && size > u64::from(u32::MAX))
            || bytes[4..4 + width] != size_bytes[..width]
            || bytes[4 + width..] != size_bytes[..width]
        {
            return Err(invalid_archive(
                "data descriptor disagrees with the central directory",
            ));
        }
        Ok(())
    }
}

impl ReaderAt for ArchiveSource {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        check_cancelled(&self.cancellation).map_err(io::Error::other)?;
        let allowed = self.length.saturating_sub(offset).min(buffer.len() as u64) as usize;
        if allowed == 0 {
            return Ok(0);
        }
        let mut stream = self
            .stream
            .lock()
            .map_err(|_| io::Error::other("ZIP stream lock poisoned"))?;
        check_cancelled(&self.cancellation).map_err(io::Error::other)?;
        let position = stream.seek(SeekFrom::Start(offset));
        check_cancelled(&self.cancellation).map_err(io::Error::other)?;
        if position? != offset {
            return Err(io::Error::other(
                "ZIP stream did not seek to the requested offset",
            ));
        }
        let count = stream.read(&mut buffer[..allowed]);
        check_cancelled(&self.cancellation).map_err(io::Error::other)?;
        let count = count?;
        if count > allowed {
            return Err(io::Error::other(
                "ZIP stream returned an invalid byte count",
            ));
        }
        Ok(count)
    }
}

fn validate_relative(path: &str) -> Result<(), IoError> {
    if path.contains('\0') {
        return Err(PathError::Nul.into());
    }
    if path.starts_with(['/', '\\']) || path.contains(':') {
        return Err(IoError::OutsideRoot);
    }
    if path.bytes().any(|byte| byte.is_ascii_control()) {
        return Err(IoError::UnsupportedPath);
    }
    Ok(())
}

fn relative_path(path: &str) -> Result<AssetPath, IoError> {
    validate_relative(path)?;
    if path == "." {
        return Err(PathError::Empty.into());
    }
    AssetPath::new(path).map_err(|error| match error {
        PathError::Escape => IoError::OutsideRoot,
        error => error.into(),
    })
}

fn is_directory(record: &ZipFileHeaderRecord<'_>, name: &str) -> Result<bool, ImportError> {
    let attributes = record.external_attributes();
    let unix_kind = match record.version_made_by().creator_system() {
        CreatorSystem::UNIX | CreatorSystem::MACOS => (attributes >> 16) & 0o170000,
        _ => 0,
    };
    if !matches!(unix_kind, 0 | 0o040000 | 0o100000) {
        return Err(invalid_archive("unsupported filesystem entry type"));
    }
    Ok(name.ends_with(['/', '\\']) || unix_kind == 0o040000 || attributes & 0x10 != 0)
}

fn read_bounded(
    mut reader: impl Read,
    ceiling: usize,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, IoError> {
    let mut bytes = Vec::new();
    let mut scratch = [0; 8 * 1024];
    loop {
        check_cancelled(cancellation)?;
        let remaining = ceiling - bytes.len();
        let request = remaining.saturating_add(1).min(scratch.len());
        let read = reader.read(&mut scratch[..request]);
        check_cancelled(cancellation)?;
        let read = match read {
            Ok(0) => return Ok(bytes),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        if read > request {
            return Err(io::Error::other("ZIP decoder returned an invalid byte count").into());
        }
        if read > remaining {
            return Err(invalid_entry("decoded ZIP entry exceeds its declared size").into());
        }
        let needed = bytes.len() + read;
        if needed > bytes.capacity() {
            let capacity = needed.max(bytes.capacity().saturating_mul(2)).min(ceiling);
            bytes
                .try_reserve_exact(capacity - bytes.len())
                .map_err(io::Error::other)?;
        }
        bytes.extend_from_slice(&scratch[..read]);
    }
}

fn invalid_archive(error: impl fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("invalid ZIP archive: {error}"))
}

fn invalid_entry(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, Write};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use flate2::{Compression, write::DeflateEncoder};
    use rawzip::{Header, ZipArchiveWriter, extra_fields::ExtraFieldId, path::EntryPath};

    use super::*;

    fn zip(dirs: &[&str], files: &[(&str, &[u8], CompressionMethod)]) -> SharedBytes {
        zip_bytes(dirs, files, None).into()
    }

    fn zip_bytes(
        dirs: &[&str],
        files: &[(&str, &[u8], CompressionMethod)],
        alignment: Option<u64>,
    ) -> Vec<u8> {
        let mut writer = ZipArchiveWriter::new(Vec::new());
        for dir in dirs {
            writer.new_dir(*dir).create().unwrap();
        }
        for &(path, contents, method) in files {
            let offset = writer.stream_offset() + 30 + path.len() as u64;
            let mut file = writer
                .new_file(EntryPath::verbatim(path.as_bytes()))
                .compression_method(method);
            if let Some(alignment) = alignment
                && !offset.is_multiple_of(alignment)
            {
                let padding = (alignment - (offset + 4) % alignment) % alignment;
                file = file
                    .extra_field(
                        ExtraFieldId::new(0x1986),
                        &[0; 64][..padding as usize],
                        Header::LOCAL,
                    )
                    .unwrap();
            }
            let (mut entry, config) = file.start().unwrap();
            let descriptor = if method == CompressionMethod::DEFLATE {
                let mut data = config.wrap(DeflateEncoder::new(&mut entry, Compression::fast()));
                data.write_all(contents).unwrap();
                let (encoder, descriptor) = data.finish().unwrap();
                encoder.finish().unwrap();
                descriptor
            } else {
                let mut data = config.wrap(&mut entry);
                data.write_all(contents).unwrap();
                data.finish().unwrap().1
            };
            entry.finish(descriptor).unwrap();
        }
        writer.finish().unwrap()
    }

    fn open_bytes(archive: &ZipAssetIo, path: &AssetPath) -> SharedBytes {
        let AssetHandle::Bytes(bytes) = archive.open(path).unwrap() else {
            panic!("ZIP entries should return shared bytes");
        };
        bytes
    }

    const ALIGNMENT: NonZeroU64 = NonZeroU64::new(64).unwrap();
    const STORED: CompressionMethod = CompressionMethod::STORE;

    fn aligned_zip(files: &[(&str, &[u8], CompressionMethod)]) -> Vec<u8> {
        zip_bytes(&[], files, Some(ALIGNMENT.get()))
    }

    #[test]
    fn aligned_stored_root_follows_local_headers_and_skips_directories() {
        let mut bytes = zip_bytes(
            &["assets/"],
            &[
                ("z.usda", b"#usda 1.0\n", STORED),
                ("a.usda", b"#usda 1.0\n", STORED),
                ("zero.bin", b"", STORED),
            ],
            Some(ALIGNMENT.get()),
        );
        let directory = bytes
            .windows(4)
            .position(|sig| sig == b"PK\x01\x02")
            .unwrap();
        let first_file = directory + 46 + "assets/".len();
        let file_record_size = 46 + "z.usda".len();
        bytes[first_file..first_file + 2 * file_record_size].rotate_left(file_record_size);

        let archive = ZipAssetIo::from_bytes(bytes.into(), &ImportLimits::default()).unwrap();
        let root = archive.aligned_stored_root(ALIGNMENT).unwrap();
        assert_eq!(root.as_str(), "z.usda");
        assert_eq!(open_bytes(&archive, root).as_ref(), b"#usda 1.0\n");
        assert!(open_bytes(&archive, &AssetPath::new("zero.bin").unwrap()).is_empty());
    }

    #[test]
    fn stored_profile_checks_alignment_and_compression_beyond_the_root() {
        let root = ("root.usda", b"#usda 1.0\n".as_slice(), STORED);
        let deflated = aligned_zip(&[root, ("image.png", b"image", CompressionMethod::DEFLATE)]);
        let mut unaligned = aligned_zip(&[root, ("image.png", b"image", STORED)]);
        // Decrease the second local extra field's length without touching the root.
        let second = 64 + root.1.len() + 16;
        unaligned[second + 28] -= 1;

        for (bytes, expected) in [
            (deflated, "must use Stored compression"),
            (unaligned, "is not aligned"),
        ] {
            let archive = ZipAssetIo::from_bytes(bytes.into(), &ImportLimits::default()).unwrap();
            let root = AssetPath::new("root.usda").unwrap();
            assert_eq!(open_bytes(&archive, &root).as_ref(), b"#usda 1.0\n");
            let error = archive.aligned_stored_root(ALIGNMENT).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn stored_profile_checks_local_headers_and_data_descriptors() {
        let valid = aligned_zip(&[("root.usda", b"#usda 1.0\n", STORED)]);
        let descriptor = 64 + b"#usda 1.0\n".len();
        for offset in [6, 8, 14, 18, 22, 30, descriptor, descriptor + 4] {
            let mut bytes = valid.clone();
            bytes[offset] ^= 1;
            let archive = ZipAssetIo::from_bytes(bytes.into(), &ImportLimits::default()).unwrap();
            assert!(matches!(
                archive.aligned_stored_root(ALIGNMENT).unwrap_err().kind(),
                ImportErrorKind::InvalidData { .. }
            ));
        }
    }

    #[test]
    fn stored_profile_rejects_overlapping_local_members() {
        let root = b"#usda 1.0\n";
        let mut bytes =
            aligned_zip(&[("root.usda", root, STORED), ("image.png", b"image", STORED)]);
        let directory = bytes
            .windows(4)
            .position(|sig| sig == b"PK\x01\x02")
            .unwrap();
        // Make the first payload cross into the following local file header.
        let size = (root.len() as u32 + 17).to_le_bytes();
        bytes[directory + 20..directory + 24].copy_from_slice(&size);
        bytes[directory + 24..directory + 28].copy_from_slice(&size);
        let archive = ZipAssetIo::from_bytes(bytes.into(), &ImportLimits::default()).unwrap();
        let error = archive.aligned_stored_root(ALIGNMENT).unwrap_err();
        assert!(error.to_string().contains("overlapping local entries"));
    }

    #[test]
    fn stored_profile_rejects_unindexed_first_local_member() {
        let mut bytes = aligned_zip(&[
            ("preview.png", b"preview", STORED),
            ("root.usda", b"#usda 1.0\n", STORED),
        ]);
        let directory = bytes
            .windows(4)
            .position(|sig| sig == b"PK\x01\x02")
            .unwrap();
        bytes.drain(directory..directory + 46 + "preview.png".len());
        let eocd = bytes.len() - 22;
        bytes[eocd + 8..eocd + 10].copy_from_slice(&1u16.to_le_bytes());
        bytes[eocd + 10..eocd + 12].copy_from_slice(&1u16.to_le_bytes());
        bytes[eocd + 12..eocd + 16].copy_from_slice(&((eocd - directory) as u32).to_le_bytes());

        let archive = ZipAssetIo::from_bytes(bytes.into(), &ImportLimits::default()).unwrap();
        assert_eq!(archive.entries().count(), 1);
        let error = archive.aligned_stored_root(ALIGNMENT).unwrap_err();
        assert!(error.to_string().contains("first local entry"));
    }

    #[test]
    fn stored_profile_reserves_and_releases_shared_working_bytes() {
        let backing: SharedBytes = aligned_zip(&[("root.usda", b"#usda 1.0\n", STORED)]).into();
        let backing_len = backing.len() as u64;
        let limits = ImportLimits::default();
        let budget = SharedByteBudget::new(limits.max_total_bytes);
        budget
            .reserve("archive backing", backing_len)
            .unwrap()
            .commit();
        let archive = ZipAssetIo::with_budget(
            AssetHandle::Bytes(backing),
            &limits,
            CancellationToken::new(),
            budget.clone(),
        )
        .unwrap();
        let occupied = budget
            .reserve(
                "decoder scratch",
                limits.max_total_bytes - backing_len - index_entry_bytes("root.usda"),
            )
            .unwrap();
        let error = archive.aligned_stored_root(ALIGNMENT).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { .. }
        ));
        drop(occupied);
        assert_eq!(
            archive.aligned_stored_root(ALIGNMENT).unwrap().as_str(),
            "root.usda"
        );
        assert_eq!(budget.used(), backing_len + index_entry_bytes("root.usda"));
    }

    #[test]
    fn shared_budget_charges_a_verified_entry_once_after_backing_admission() {
        let backing = zip(&[], &[("side.bin", b"data", CompressionMethod::STORE)]);
        let backing_len = backing.len() as u64;
        let indexed = backing_len + index_entry_bytes("side.bin");
        let limits = ImportLimits::default().with_max_total_bytes(indexed + 4);
        let budget = SharedByteBudget::new(limits.max_total_bytes);
        budget
            .reserve("archive backing", backing_len)
            .unwrap()
            .commit();
        let archive = ZipAssetIo::with_budget(
            AssetHandle::Bytes(backing),
            &limits,
            CancellationToken::new(),
            budget.clone(),
        )
        .unwrap();
        let path = AssetPath::new("side.bin").unwrap();
        let scratch = budget.reserve("decoder scratch", 1).unwrap();
        assert!(matches!(archive.open(&path), Err(IoError::LimitExceeded {
            resource: "ZIP total bytes", maximum, actual,
        }) if maximum == indexed + 4 && actual == indexed + 5));
        drop(scratch);

        let bytes = open_bytes(&archive, &path);
        assert_eq!(bytes.as_ref(), b"data");
        assert!(SharedBytes::ptr_eq(&bytes, &open_bytes(&archive, &path)));
        assert_eq!(budget.used(), limits.max_total_bytes);
    }

    #[test]
    fn index_lifetime_and_concurrent_deflate_share_one_charge() {
        let payload = vec![42; 64 * 1024];
        let backing = zip(&[], &[("part", &payload, CompressionMethod::DEFLATE)]);
        let index = (size_of::<(AssetPath, ArchiveEntry)>() + "part".len()) as u64;
        let base = backing.len() as u64;
        let limits = ImportLimits::default().with_max_total_bytes(base + index - 1);
        let error = ZipAssetIo::from_bytes(backing.clone(), &limits).unwrap_err();
        assert!(
            matches!(error.kind(),ImportErrorKind::LimitExceeded {resource:"ZIP index bytes",actual,maximum} if *actual == base+index && *maximum == base+index-1)
        );
        let total = base + index + payload.len() as u64;
        let archive = ZipAssetIo::from_bytes(backing, &limits.with_max_total_bytes(total)).unwrap();
        let budget = archive.budget.clone();
        assert_eq!(budget.used(), base + index);
        let barrier = std::sync::Barrier::new(8);
        let path = AssetPath::new("part").unwrap();
        std::thread::scope(|scope| {
            let readers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        open_bytes(&archive, &path)
                    })
                })
                .collect();
            let bytes: Vec<_> = readers
                .into_iter()
                .map(|reader| reader.join().unwrap())
                .collect();
            assert_eq!(bytes[0].as_ref(), payload);
            assert!(
                bytes
                    .iter()
                    .all(|item| SharedBytes::ptr_eq(item, &bytes[0]))
            );
        });
        assert_eq!(budget.used(), total);
        drop(archive);
        assert_eq!(budget.used(), total - index);
    }

    #[test]
    fn resolves_internal_sidecars_and_shares_verified_entries() {
        let backing = zip(
            &["models/"],
            &[
                ("models/./scene.model", b"model", CompressionMethod::STORE),
                ("images/color.bin", b"texture", CompressionMethod::DEFLATE),
                ("models/empty.bin", b"", CompressionMethod::STORE),
            ],
        );
        let archive = ZipAssetIo::from_bytes(backing.clone(), &ImportLimits::default()).unwrap();
        assert!(backing.try_into_vec().is_err());
        let mut entries: Vec<_> = archive.entries().map(AssetPath::as_str).collect();
        entries.sort_unstable();
        assert_eq!(
            entries,
            ["images/color.bin", "models/empty.bin", "models/scene.model"]
        );

        let origin = AssetPath::new("models/scene.model").unwrap();
        assert_eq!(archive.entry_size(&origin), Some(5));
        assert_eq!(open_bytes(&archive, &origin).as_ref(), b"model");
        let path = archive.resolve(&origin, r"..\images\color.bin").unwrap();
        assert_eq!(path.as_str(), "images/color.bin");
        archive.check_resolved_reference(&origin, &path).unwrap();
        let bytes = open_bytes(&archive, &path);
        assert_eq!(bytes.as_ref(), b"texture");
        assert!(SharedBytes::ptr_eq(&bytes, &open_bytes(&archive, &path)));
        assert!(archive.exists(&path));
        assert_eq!(archive.entry_size(&path), Some(7));
        assert!(!archive.exists(&AssetPath::new("models").unwrap()));
        assert!(open_bytes(&archive, &AssetPath::new("models/empty.bin").unwrap()).is_empty());
        let missing = archive.resolve(&origin, "missing.bin").unwrap();
        assert!(!archive.exists(&missing));
        assert!(
            matches!(archive.open(&missing), Err(IoError::Io(error)) if error.kind() == io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn rejects_paths_outside_the_archive_namespace() {
        let archive = ZipAssetIo::from_bytes(zip(&[], &[]), &ImportLimits::default()).unwrap();
        let origin = AssetPath::new("models/scene.model").unwrap();
        for path in [
            "/fixtures/item.bin",
            r"\fixtures\item.bin",
            "Q:fixture.bin",
            "asset://fixture/item.bin",
            "../outside.bin",
            "a\0b",
            "a\nb",
        ] {
            assert!(relative_path(path).is_err(), "{path:?}");
            assert!(
                archive
                    .resolve(&AssetPath::new("scene.model").unwrap(), path)
                    .is_err(),
                "{path:?}"
            );
            if let Ok(path) = AssetPath::new(path) {
                assert!(archive.check_resolved_reference(&origin, &path).is_err());
                assert!(archive.check_resolved_reference(&path, &origin).is_err());
            }
        }
        assert!(matches!(
            archive.resolve(&origin, "../../outside.bin"),
            Err(IoError::OutsideRoot)
        ));
        let absolute = AssetPath::new("/fixtures/scene.model").unwrap();
        assert!(matches!(
            archive.resolve(&absolute, "item.bin"),
            Err(IoError::OutsideRoot)
        ));
        assert!(!archive.exists(&absolute));
    }

    #[test]
    fn rejects_exact_and_normalized_duplicate_names() {
        for duplicate in ["models/item.bin", "models/./item.bin", r"models\item.bin"] {
            let bytes = zip(
                &[],
                &[
                    ("models/item.bin", b"first", CompressionMethod::STORE),
                    (duplicate, b"second", CompressionMethod::STORE),
                ],
            );
            let error = ZipAssetIo::from_bytes(bytes, &ImportLimits::default()).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("duplicate normalized entry name")
            );
        }
    }

    #[test]
    fn directory_records_count_toward_the_entry_limit() {
        let bytes = zip(
            &["folder/"],
            &[("folder/item.bin", b"one", CompressionMethod::STORE)],
        );
        let limits = ImportLimits::default().with_max_files(1);
        let error = ZipAssetIo::from_bytes(bytes, &limits).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "ZIP entries",
                actual: 2,
                maximum: 1
            }
        ));
    }

    #[test]
    fn enforces_file_and_total_budgets_with_normal_zip_entries() {
        let payload = [b'x'; 4096];
        let backing = zip(
            &[],
            &[
                ("first.bin", &payload, CompressionMethod::DEFLATE),
                ("second.bin", b"two", CompressionMethod::STORE),
            ],
        );
        let backing_len = backing.len() as u64;
        let first = AssetPath::new("first.bin").unwrap();
        let second = AssetPath::new("second.bin").unwrap();

        let limits = ImportLimits::default().with_max_total_bytes(backing_len - 1);
        let error = ZipAssetIo::from_bytes(backing.clone(), &limits).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "ZIP total bytes",
                ..
            }
        ));

        let limits = ImportLimits::default().with_max_file_bytes(backing_len);
        assert!(backing_len < payload.len() as u64);
        let archive = ZipAssetIo::from_bytes(backing.clone(), &limits).unwrap();
        assert!(matches!(
            archive.open(&first),
            Err(IoError::LimitExceeded { resource: "ZIP entry bytes", actual: 4096, maximum })
                if maximum == backing_len
        ));
        assert_eq!(open_bytes(&archive, &second).as_ref(), b"two");

        let limits = ImportLimits::default().with_max_total_bytes(
            backing_len
                + index_entry_bytes("first.bin")
                + index_entry_bytes("second.bin")
                + payload.len() as u64,
        );
        let archive = ZipAssetIo::from_bytes(backing, &limits).unwrap();
        let bytes = open_bytes(&archive, &first);
        assert_eq!(bytes.as_ref(), payload);
        assert!(matches!(
            archive.open(&second),
            Err(IoError::LimitExceeded { resource: "ZIP total bytes", actual, maximum })
                if maximum == limits.max_total_bytes && actual == maximum + 3
        ));
        assert!(SharedBytes::ptr_eq(&bytes, &open_bytes(&archive, &first)));
    }

    #[test]
    fn failed_verification_releases_the_reserved_bytes() {
        let mut backing = zip(
            &[],
            &[
                ("damaged.bin", b"bad", CompressionMethod::STORE),
                ("good.bin", b"one", CompressionMethod::STORE),
            ],
        )
        .to_vec();
        let directory = backing
            .windows(4)
            .position(|sig| sig == b"PK\x01\x02")
            .unwrap();
        backing[directory + 16] ^= 1;
        let limits = ImportLimits::default().with_max_total_bytes(
            backing.len() as u64
                + index_entry_bytes("damaged.bin")
                + index_entry_bytes("good.bin")
                + 3,
        );
        let archive = ZipAssetIo::from_bytes(backing.into(), &limits).unwrap();
        let damaged = AssetPath::new("damaged.bin").unwrap();
        for _ in 0..2 {
            assert!(matches!(
                archive.open(&damaged),
                Err(IoError::Io(error)) if error.kind() == io::ErrorKind::InvalidData
            ));
        }
        assert_eq!(
            open_bytes(&archive, &AssetPath::new("good.bin").unwrap()).as_ref(),
            b"one"
        );
    }

    #[test]
    fn bounded_read_stops_after_a_single_excess_byte() {
        let data = [b'x'; 20_000];
        let mut source = Cursor::new(&data);
        let cancellation = CancellationToken::new();
        let error = read_bounded(&mut source, 17_000, &cancellation).unwrap_err();
        assert!(matches!(error, IoError::Io(error) if error.kind() == io::ErrorKind::InvalidData));
        assert_eq!(source.position(), 17_001);
        assert_eq!(
            read_bounded(Cursor::new(&data), data.len(), &cancellation).unwrap(),
            data
        );
        assert!(
            read_bounded(io::empty(), 0, &cancellation)
                .unwrap()
                .is_empty()
        );
    }

    struct CountingStream {
        cursor: Cursor<SharedBytes>,
        bytes_read: Arc<AtomicUsize>,
        cancel_on_read: Option<(u64, usize, CancellationToken)>,
    }

    impl Read for CountingStream {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let start = self.cursor.position();
            let count = self.cursor.read(buffer)?;
            self.bytes_read.fetch_add(count, Ordering::Relaxed);
            if let Some((offset, remaining, token)) = &mut self.cancel_on_read
                && start == *offset
            {
                *remaining = remaining.saturating_sub(1);
                if *remaining == 0 {
                    token.cancel();
                }
            }
            Ok(count)
        }
    }

    impl Seek for CountingStream {
        fn seek(&mut self, offset: SeekFrom) -> io::Result<u64> {
            self.cursor.seek(offset)
        }
    }

    impl AssetStream for CountingStream {}

    #[test]
    fn stored_profile_cancels_during_local_header_read_and_releases_working_bytes() {
        let bytes = aligned_zip(&[("root.usda", b"#usda 1.0\n", STORED)]);
        let backing_len = bytes.len() as u64;
        let cancellation = CancellationToken::new();
        let stream = CountingStream {
            cursor: Cursor::new(bytes.into()),
            bytes_read: Arc::default(),
            // The local variable-length header is first read during profile validation.
            cancel_on_read: Some((30, 1, cancellation.clone())),
        };
        let archive = ZipAssetIo::from_handle_with_cancellation(
            AssetHandle::Stream(Box::new(stream)),
            &ImportLimits::default(),
            cancellation,
        )
        .unwrap();
        let error = archive.aligned_stored_root(ALIGNMENT).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        assert_eq!(
            archive.budget.used(),
            backing_len + index_entry_bytes("root.usda")
        );
    }

    #[test]
    fn cancellation_during_directory_indexing_is_reported_as_cancelled() {
        let backing = zip(&[], &[("item.bin", b"data", CompressionMethod::STORE)]);
        let directory = backing
            .windows(4)
            .position(|sig| sig == b"PK\x01\x02")
            .unwrap();
        let cancellation = CancellationToken::new();
        let stream = CountingStream {
            cursor: Cursor::new(backing),
            bytes_read: Arc::default(),
            // The locator probes the directory before the iterator reads it.
            cancel_on_read: Some((directory as u64, 2, cancellation.clone())),
        };
        let error = ZipAssetIo::from_handle_with_cancellation(
            AssetHandle::Stream(Box::new(stream)),
            &ImportLimits::default(),
            cancellation,
        )
        .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    }

    #[test]
    fn bounded_read_checks_cancellation_after_each_chunk() {
        let cancellation = CancellationToken::new();
        let mut stream = CountingStream {
            cursor: Cursor::new(vec![0; 24 * 1024].into()),
            bytes_read: Arc::default(),
            cancel_on_read: Some((8 * 1024, 1, cancellation.clone())),
        };
        assert!(matches!(
            read_bounded(&mut stream, 24 * 1024, &cancellation),
            Err(IoError::Cancelled)
        ));
        assert_eq!(stream.cursor.position(), 16 * 1024);
    }

    #[test]
    fn byte_backing_supports_cancellation_at_index_and_cache_access() {
        let backing = zip(&[], &[("item.bin", b"data", CompressionMethod::STORE)]);
        let limits = ImportLimits::default();
        let cancellation = CancellationToken::new();
        let archive = ZipAssetIo::from_bytes_with_cancellation(
            backing.clone(),
            &limits,
            cancellation.clone(),
        )
        .unwrap();
        let path = AssetPath::new("item.bin").unwrap();
        assert_eq!(open_bytes(&archive, &path).as_ref(), b"data");
        cancellation.cancel();
        assert!(matches!(archive.open(&path), Err(IoError::Cancelled)));
        let error =
            ZipAssetIo::from_bytes_with_cancellation(backing, &limits, cancellation).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    }

    #[test]
    fn seekable_backing_avoids_full_reads_and_reuses_cached_entries() {
        let payload = [b'x'; 8192];
        let backing = zip(&[], &[("item.bin", &payload, CompressionMethod::STORE)]);
        let bytes_read = Arc::new(AtomicUsize::new(0));
        let stream = CountingStream {
            cursor: Cursor::new(backing),
            bytes_read: Arc::clone(&bytes_read),
            cancel_on_read: None,
        };
        let archive = ZipAssetIo::from_handle(
            AssetHandle::Stream(Box::new(stream)),
            &ImportLimits::default(),
        )
        .unwrap();
        let after_index = bytes_read.load(Ordering::Relaxed);
        assert!(after_index < payload.len());
        let path = AssetPath::new("item.bin").unwrap();
        assert!(archive.exists(&path));
        assert_eq!(bytes_read.load(Ordering::Relaxed), after_index);

        let first = open_bytes(&archive, &path);
        let after_read = bytes_read.load(Ordering::Relaxed);
        assert_eq!(first.as_ref(), payload);
        assert!(after_read >= after_index + payload.len());
        assert!(SharedBytes::ptr_eq(&first, &open_bytes(&archive, &path)));
        assert_eq!(bytes_read.load(Ordering::Relaxed), after_read);
    }
}
