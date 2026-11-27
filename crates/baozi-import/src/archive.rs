use std::collections::{HashMap, hash_map::Entry};
use std::fmt;
use std::io::{self, Cursor, Read, SeekFrom};
use std::sync::{Arc, Mutex};

use flate2::read::DeflateDecoder;
use rawzip::{
    CompressionMethod, CreatorSystem, ReaderAt, ZipArchive, ZipArchiveEntryWayfinder,
    ZipFileHeaderRecord, ZipLocator,
};

use crate::limits::check_limit;
use crate::{
    AssetHandle, AssetIo, AssetPath, AssetStream, ImportError, ImportErrorKind, ImportLimits,
    IoError, PathError,
};

/// A read-only namespace over a ZIP archive, without access to the host filesystem.
///
/// Names are UTF-8, normalized as relative [`AssetPath`]s, and compared case-sensitively.
/// Invalid UTF-8 and duplicate normalized names are rejected instead of being remapped.
/// Only unencrypted Stored and Deflate entries are supported.
///
/// The backing length counts toward both the file and total byte limits. The total also
/// includes decoded files retained in this adapter's shared cache.
pub struct ZipAssetIo {
    archive: ZipArchive<ArchiveSource>,
    index: HashMap<AssetPath, ArchiveEntry>,
    cache: Mutex<Cache>,
    limits: ImportLimits,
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
    },
}

struct Cache {
    bytes_in_use: u64,
    files: HashMap<AssetPath, Arc<[u8]>>,
}

impl ZipAssetIo {
    /// Indexes an opened archive. A stream is read in place and must keep its contents
    /// stable for the lifetime of the adapter.
    pub fn from_handle(handle: AssetHandle, limits: &ImportLimits) -> Result<Self, ImportError> {
        match handle {
            AssetHandle::Bytes(bytes) => Self::from_bytes(bytes, limits),
            AssetHandle::Stream(stream) => Self::from_reader(stream, limits),
        }
    }

    /// Indexes an archive while reusing the supplied backing allocation.
    pub fn from_bytes(bytes: Arc<[u8]>, limits: &ImportLimits) -> Result<Self, ImportError> {
        Self::from_reader(Box::new(Cursor::new(bytes)), limits)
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

    fn from_reader(
        mut stream: Box<dyn AssetStream>,
        limits: &ImportLimits,
    ) -> Result<Self, ImportError> {
        let length = stream
            .seek(SeekFrom::End(0))
            .map_err(|error| ImportErrorKind::Processing(Box::new(error)))?;
        check_limit("ZIP archive bytes", length, limits.max_file_bytes)?;
        check_limit("ZIP total bytes", length, limits.max_total_bytes)?;

        let scratch_size =
            length.clamp(128, rawzip::MAX_CENTRAL_DIRECTORY_RECORD_SIZE as u64) as usize;
        let mut scratch = Vec::new();
        scratch
            .try_reserve_exact(scratch_size)
            .map_err(|_| ImportErrorKind::Allocation {
                resource: "ZIP directory scratch bytes",
                additional: scratch_size,
            })?;
        scratch.resize(scratch_size, 0);
        let source = ArchiveSource {
            stream: Mutex::new(stream),
            length,
        };
        let archive = ZipLocator::new()
            .locate_in_reader(source, &mut scratch, length)
            .map_err(|(_, error)| invalid_archive(error))?;

        let mut index = HashMap::new();
        let mut records = archive.entries(&mut scratch);
        while let Some(record) = records.next_entry().map_err(invalid_archive)? {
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
                }
            };
            index
                .try_reserve(1)
                .map_err(|_| ImportErrorKind::Allocation {
                    resource: "ZIP index entries",
                    additional: 1,
                })?;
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
            cache: Mutex::new(Cache {
                bytes_in_use: length,
                files: HashMap::new(),
            }),
            limits: *limits,
        })
    }
}

impl AssetIo for ZipAssetIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        let (wayfinder, method) = match self.index.get(path) {
            Some(&ArchiveEntry::File { wayfinder, method }) => (wayfinder, method),
            Some(ArchiveEntry::Directory) => return Err(IoError::UnsupportedPath),
            None => return Err(io::Error::from(io::ErrorKind::NotFound).into()),
        };
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| io::Error::other("ZIP cache lock poisoned"))?;
        if let Some(bytes) = cache.files.get(path) {
            return Ok(AssetHandle::Bytes(Arc::clone(bytes)));
        }

        let declared = wayfinder.uncompressed_size_hint();
        if declared > self.limits.max_file_bytes {
            return Err(invalid_entry("ZIP entry exceeds the file byte limit").into());
        }
        if declared > self.limits.max_total_bytes - cache.bytes_in_use {
            return Err(invalid_entry("ZIP entry exceeds the remaining total byte limit").into());
        }
        let ceiling = usize::try_from(declared)
            .ok()
            .filter(|size| *size <= isize::MAX as usize)
            .ok_or_else(|| invalid_entry("ZIP entry is too large to buffer on this target"))?;
        let entry = self
            .archive
            .get_entry(wayfinder)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if entry.compressed_data_range().1 > self.archive.directory_offset() {
            return Err(invalid_entry("ZIP entry data extends beyond the ZIP data area").into());
        }
        let source = entry.reader();
        let compressed = wayfinder.compressed_size_hint();
        let bytes = if method == CompressionMethod::STORE {
            if compressed != declared {
                return Err(invalid_entry("stored ZIP entry sizes do not match").into());
            }
            read_bounded(entry.verifying_reader(source), ceiling)?
        } else {
            let mut verified = entry.verifying_reader(DeflateDecoder::new(source));
            let bytes = read_bounded(&mut verified, ceiling)?;
            if verified.into_inner().total_in() != compressed {
                return Err(invalid_entry(
                    "deflated ZIP entry did not consume its compressed data",
                )
                .into());
            }
            bytes
        };

        cache.files.try_reserve(1).map_err(io::Error::other)?;
        let bytes: Arc<[u8]> = bytes.into();
        cache.bytes_in_use += bytes.len() as u64;
        cache.files.insert(path.clone(), Arc::clone(&bytes));
        Ok(AssetHandle::Bytes(bytes))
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
}

struct ArchiveSource {
    stream: Mutex<Box<dyn AssetStream>>,
    length: u64,
}

impl ReaderAt for ArchiveSource {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        let allowed = self.length.saturating_sub(offset).min(buffer.len() as u64) as usize;
        if allowed == 0 {
            return Ok(0);
        }
        let mut stream = self
            .stream
            .lock()
            .map_err(|_| io::Error::other("ZIP stream lock poisoned"))?;
        if stream.seek(SeekFrom::Start(offset))? != offset {
            return Err(io::Error::other(
                "ZIP stream did not seek to the requested offset",
            ));
        }
        let count = stream.read(&mut buffer[..allowed])?;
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

fn read_bounded(mut reader: impl Read, ceiling: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut scratch = [0; 8 * 1024];
    loop {
        let remaining = ceiling - bytes.len();
        let request = remaining.saturating_add(1).min(scratch.len());
        let read = match reader.read(&mut scratch[..request]) {
            Ok(0) => return Ok(bytes),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if read > request {
            return Err(io::Error::other(
                "ZIP decoder returned an invalid byte count",
            ));
        }
        if read > remaining {
            return Err(invalid_entry("decoded ZIP entry exceeds its byte limit"));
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    use flate2::{Compression, write::DeflateEncoder};
    use rawzip::{ZipArchiveWriter, path::EntryPath};

    use super::*;

    fn zip(dirs: &[&str], files: &[(&str, &[u8], CompressionMethod)]) -> Arc<[u8]> {
        let mut writer = ZipArchiveWriter::new(Vec::new());
        for dir in dirs {
            writer.new_dir(*dir).create().unwrap();
        }
        for &(path, contents, method) in files {
            let (mut entry, config) = writer
                .new_file(EntryPath::verbatim(path.as_bytes()))
                .compression_method(method)
                .start()
                .unwrap();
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
        writer.finish().unwrap().into()
    }

    fn open_bytes(archive: &ZipAssetIo, path: &AssetPath) -> Arc<[u8]> {
        let AssetHandle::Bytes(bytes) = archive.open(path).unwrap() else {
            panic!("ZIP entries should return shared bytes");
        };
        bytes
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
        let archive =
            ZipAssetIo::from_bytes(Arc::clone(&backing), &ImportLimits::default()).unwrap();
        assert_eq!(Arc::strong_count(&backing), 2);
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
        let bytes = open_bytes(&archive, &path);
        assert_eq!(bytes.as_ref(), b"texture");
        assert!(Arc::ptr_eq(&bytes, &open_bytes(&archive, &path)));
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
        let limits = ImportLimits {
            max_files: 1,
            ..ImportLimits::default()
        };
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

        let limits = ImportLimits {
            max_total_bytes: backing_len - 1,
            ..ImportLimits::default()
        };
        let error = ZipAssetIo::from_bytes(Arc::clone(&backing), &limits).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "ZIP total bytes",
                ..
            }
        ));

        let limits = ImportLimits {
            max_file_bytes: backing_len,
            ..ImportLimits::default()
        };
        assert!(backing_len < payload.len() as u64);
        let archive = ZipAssetIo::from_bytes(Arc::clone(&backing), &limits).unwrap();
        assert!(
            matches!(archive.open(&first), Err(IoError::Io(error)) if error.to_string().contains("file byte limit"))
        );
        assert_eq!(open_bytes(&archive, &second).as_ref(), b"two");

        let limits = ImportLimits {
            max_total_bytes: backing_len + payload.len() as u64,
            ..ImportLimits::default()
        };
        let archive = ZipAssetIo::from_bytes(backing, &limits).unwrap();
        let bytes = open_bytes(&archive, &first);
        assert_eq!(bytes.as_ref(), payload);
        assert!(
            matches!(archive.open(&second), Err(IoError::Io(error)) if error.to_string().contains("total byte limit"))
        );
        assert!(Arc::ptr_eq(&bytes, &open_bytes(&archive, &first)));
    }

    #[test]
    fn bounded_read_stops_after_a_single_excess_byte() {
        let data = [b'x'; 20_000];
        let mut source = Cursor::new(&data);
        let error = read_bounded(&mut source, 17_000).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(source.position(), 17_001);
        assert_eq!(read_bounded(Cursor::new(&data), data.len()).unwrap(), data);
        assert!(read_bounded(io::empty(), 0).unwrap().is_empty());
    }

    struct CountingStream {
        cursor: Cursor<Arc<[u8]>>,
        bytes_read: Arc<AtomicUsize>,
    }

    impl Read for CountingStream {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = self.cursor.read(buffer)?;
            self.bytes_read.fetch_add(count, Ordering::Relaxed);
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
    fn seekable_backing_avoids_full_reads_and_reuses_cached_entries() {
        let payload = [b'x'; 8192];
        let backing = zip(&[], &[("item.bin", &payload, CompressionMethod::STORE)]);
        let bytes_read = Arc::new(AtomicUsize::new(0));
        let stream = CountingStream {
            cursor: Cursor::new(backing),
            bytes_read: Arc::clone(&bytes_read),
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
        assert!(Arc::ptr_eq(&first, &open_bytes(&archive, &path)));
        assert_eq!(bytes_read.load(Ordering::Relaxed), after_read);
    }
}
