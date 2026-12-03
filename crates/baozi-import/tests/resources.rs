use baozi_core::SharedBytes;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use baozi_core::Scene;
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, AssetStream, CancellationToken, DecodeBudget, FormatImporter,
    FormatInfo, FormatRegistry, ImportContext, ImportError, ImportErrorKind, ImportLimits,
    ImportMode, Importer, IoError, MemoryAssetIo, PathError, Severity, SharedByteBudget,
    SourceLocation,
    util::uri::{data_uri_byte_len, decode_data_uri, split_data_uri},
};

struct ResourcePlugin<F>(F);

impl<F> FormatImporter for ResourcePlugin<F>
where
    F: Fn(&mut ImportContext<'_>) -> Result<(), ImportError> + Send + Sync + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo::new("resources", "Resources", &["toy"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        self.0(ctx)?;
        Ok(Scene::default())
    }
}

fn importer(
    check: impl Fn(&mut ImportContext<'_>) -> Result<(), ImportError> + Send + Sync + 'static,
) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(ResourcePlugin(check)).unwrap();
    Importer::new(registry)
}

struct TestIo<F>(F);

impl<F: Fn(&str) -> Result<AssetHandle, IoError> + Send + Sync> AssetIo for TestIo<F> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.0(path.as_str())
    }
}

struct ShortStream {
    bytes: Cursor<Vec<u8>>,
    admitted: u64,
    interrupted: bool,
}

impl ShortStream {
    fn handle(bytes: Vec<u8>, admitted: u64) -> AssetHandle {
        AssetHandle::Stream(Box::new(Self {
            bytes: Cursor::new(bytes),
            admitted,
            interrupted: false,
        }))
    }
}

impl AssetStream for ShortStream {
    fn len_hint(&self) -> Option<u64> {
        Some(1)
    }
}

impl Read for ShortStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        assert!(buffer.len() <= 64 * 1024);
        if !std::mem::replace(&mut self.interrupted, true) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let count = buffer.len().min(7003);
        self.bytes.read(&mut buffer[..count])
    }
}

impl Seek for ShortStream {
    fn seek(&mut self, at: SeekFrom) -> io::Result<u64> {
        match at {
            SeekFrom::End(0) => Ok(self.admitted),
            _ => self.bytes.seek(at),
        }
    }
}

#[test]
fn primary_read_progress_advances_by_chunk_and_can_cancel() {
    const LENGTH: usize = 256 * 1024;
    let io = TestIo(|_: &str| Ok(ShortStream::handle(vec![42; LENGTH], LENGTH as u64)));
    let path = AssetPath::new("model.toy").unwrap();
    let importer = importer(|ctx| {
        assert_eq!(ctx.read_primary()?.len(), LENGTH);
        assert_eq!(ctx.read_primary()?.len(), LENGTH);
        Ok(())
    });
    for cancel in [false, true] {
        let stages = Arc::new(Mutex::new(Vec::new()));
        let observed = stages.clone();
        let token = CancellationToken::new();
        let options = importer
            .options()
            .clone()
            .with_cancellation(token.clone())
            .with_progress(move |event| {
                observed
                    .lock()
                    .unwrap()
                    .push((event.stage.to_owned(), event.fraction));
                if cancel && event.stage == "read" {
                    token.cancel();
                }
            });
        let result = importer.read_asset_with(&io, &path, &options);
        let observed = stages.lock().unwrap();
        assert_eq!(observed[0], ("probe".into(), Some(0.0)));
        assert_eq!(observed[1], ("parse".into(), None));
        let fractions: Vec<_> = observed
            .iter()
            .filter(|(stage, _)| stage == "read")
            .map(|(_, fraction)| fraction.unwrap())
            .collect();
        if cancel {
            assert!(matches!(
                result.unwrap_err().kind(),
                ImportErrorKind::Cancelled
            ));
            assert_eq!(fractions, [0.25]);
            assert_eq!(observed.len(), 3);
        } else {
            result.unwrap();
            assert_eq!(fractions, [0.25, 0.5, 0.75, 1.0]);
            assert_eq!(observed.last().unwrap(), &("complete".into(), Some(1.0)));
        }
    }
}

#[test]
fn stream_ranges_use_measured_length_and_keep_the_primary_at_its_entry_point() {
    const LENGTH: usize = 150_000;
    let mut bytes = vec![42; LENGTH];
    bytes[0] = 1;
    bytes[130_000..130_008].copy_from_slice(b"chunkhdr");
    let io = TestIo(|_: &str| Ok(ShortStream::handle(bytes.clone(), LENGTH as u64)));
    let import = importer(|ctx| {
        assert_eq!(ctx.primary_len(), LENGTH as u64);
        assert!(ctx.primary_shared_bytes().is_none());
        let mut chunk_header = [0; 8];
        ctx.read_primary_exact_at(130_000, &mut chunk_header)?;
        assert_eq!(&chunk_header, b"chunkhdr");
        ctx.read_primary_exact_at(1, &mut chunk_header)?;
        assert_eq!(chunk_header, [42; 8]);
        assert_eq!(ctx.read_primary_range(1, 128 * 1024)?, {
            let mut expected = vec![42; 128 * 1024];
            expected[129_999..130_007].copy_from_slice(b"chunkhdr");
            expected
        });
        assert!(ctx.read_primary_range(LENGTH as u64, 0)?.is_empty());
        let error = ctx.read_primary_range(LENGTH as u64 - 2, 3).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert_eq!(
            error.location().unwrap().byte_span,
            Some(LENGTH - 2..LENGTH + 1)
        );
        assert!(
            ctx.read_primary_exact_at(u64::MAX, &mut chunk_header)
                .is_err()
        );
        assert_eq!(ctx.budget().used(), LENGTH as u64);

        let AssetHandle::Stream(mut stream) = ctx.open_primary()? else {
            panic!("expected a stream");
        };
        stream.read_exact(&mut chunk_header).unwrap();
        assert_eq!(chunk_header[0], 1);
        assert!(matches!(
            ctx.read_primary_range(0, 1).unwrap_err().kind(),
            ImportErrorKind::StreamTaken
        ));
        Ok(())
    })
    .with_limits(ImportLimits::default().with_max_total_bytes(LENGTH as u64));
    import
        .read_asset(&io, &AssetPath::new("model.toy").unwrap())
        .unwrap();
}

#[test]
fn truncated_range_fails_and_the_admitted_prefix_remains_readable() {
    let io = TestIo(|_: &str| Ok(ShortStream::handle(b"fixture".to_vec(), 160_000)));
    importer(|ctx| {
        let error = ctx.read_primary_range(0, 128 * 1024).unwrap_err();
        assert!(matches!(error.io_error(), Some(IoError::Io(error)) if error.kind() == io::ErrorKind::UnexpectedEof));
        assert_eq!(ctx.budget().used(), 160_000);
        let mut prefix = [0; 4];
        ctx.read_primary_exact_at(0, &mut prefix)?;
        assert_eq!(&prefix, b"fixt");
        Ok(())
    })
    .with_format_id("resources")
    .read_asset(&io, &AssetPath::new("model.toy").unwrap())
    .unwrap();
}

#[test]
fn interleaved_sidecar_reads_charge_the_largest_opened_length_once() {
    let opens = AtomicUsize::new(0);
    let io = TestIo(|name: &str| match name {
        "model.toy" => Ok(AssetHandle::Bytes(SharedBytes::from(&b"m"[..]))),
        "side.bin" => {
            let length = match opens.fetch_add(1, Ordering::Relaxed) {
                0 => 4,
                1 => 6,
                _ => 5,
            };
            Ok(ShortStream::handle(b"012345ignored".to_vec(), length))
        }
        _ => Err(io::Error::from(io::ErrorKind::NotFound).into()),
    });
    let import = importer(|ctx| {
        let origin = ctx.source_path().clone();
        for (reference, expected) in [("side.bin", &b"0123"[..]), ("./side.bin", &b"012345"[..])] {
            let (_, AssetHandle::Stream(mut stream)) = ctx.open_relative(&origin, reference)?
            else {
                panic!("expected a streamed sidecar");
            };
            let mut bytes = Vec::new();
            assert_eq!(stream.len_hint(), Some(expected.len() as u64));
            stream.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, expected);
            assert_eq!(ctx.budget().used(), 1 + expected.len() as u64);
        }
        let (_, buffered) = ctx.read_relative(&origin, "side.bin")?;
        assert_eq!(buffered.as_ref(), b"01234");
        assert_eq!(ctx.budget().used(), 7);
        let (_, AssetHandle::Bytes(reopened)) = ctx.open_relative(&origin, "./side.bin")? else {
            panic!("expected cached sidecar bytes");
        };
        assert!(SharedBytes::ptr_eq(&buffered, &reopened));
        assert!(matches!(
            ctx.open_relative(&origin, "too-many.bin")
                .unwrap_err()
                .kind(),
            ImportErrorKind::LimitExceeded {
                resource: "files",
                actual: 3,
                maximum: 2
            }
        ));
        Ok(())
    })
    .with_limits(
        ImportLimits::default()
            .with_max_files(2)
            .with_max_total_bytes(7),
    );
    let path = AssetPath::new("model.toy").unwrap();
    let report = import.read_asset(&io, &path).unwrap();
    assert_eq!(
        report.loaded_assets().cloned().collect::<Vec<_>>(),
        [path, AssetPath::new("side.bin").unwrap()]
    );
    assert_eq!(opens.load(Ordering::Relaxed), 3);
}

#[test]
fn relative_open_shares_missing_errors_and_allows_retry_after_a_limit() {
    let misses = AtomicUsize::new(0);
    let io = TestIo(|name: &str| match name {
        "model.toy" => Ok(AssetHandle::Bytes(SharedBytes::from(&b"m"[..]))),
        "side.bin" => Ok(ShortStream::handle(b"side".to_vec(), 4)),
        _ => {
            misses.fetch_add(1, Ordering::Relaxed);
            Err(io::Error::from(io::ErrorKind::NotFound).into())
        }
    });
    let report = importer(|ctx| {
        let origin = ctx.source_path().clone();
        assert!(
            ctx.open_relative(&origin, "missing.bin")
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            ctx.read_relative(&origin, "./missing.bin")
                .unwrap_err()
                .is_not_found()
        );
        let reservation = ctx.reserve_bytes("temporary decode", 1)?;
        let error = ctx.open_relative(&origin, "side.bin").unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "total bytes",
                actual: 6,
                maximum: 5
            }
        ));
        drop(reservation);
        assert_eq!(ctx.read_relative(&origin, "side.bin")?.1.as_ref(), b"side");
        assert_eq!(ctx.budget().used(), 5);
        Ok(())
    })
    .with_limits(
        ImportLimits::default()
            .with_max_files(2)
            .with_max_total_bytes(5),
    )
    .read_asset(&io, &AssetPath::new("model.toy").unwrap())
    .unwrap();
    assert_eq!(report.loaded_assets().count(), 2);
    assert_eq!(misses.load(Ordering::Relaxed), 1);
}

#[test]
fn owned_reservations_and_decode_quotas_share_the_ledger() {
    let bytes = SharedByteBudget::new(12);
    let owned = {
        let clone = bytes.clone();
        clone.reserve("temporary", 4).unwrap()
    };
    bytes.reserve("source bytes", 5).unwrap().commit();
    let limits = ImportLimits::default()
        .with_max_vertices(2)
        .with_max_indices(3)
        .with_max_image_bytes(6);
    let decode = DecodeBudget::new(limits, bytes.clone()).with_resource("toy decoded bytes");
    assert!(matches!(
        decode.check_array::<u16>(2).unwrap_err().kind(),
        ImportErrorKind::LimitExceeded {
            resource: "toy decoded bytes",
            actual: 13,
            maximum: 12
        }
    ));
    drop(owned);
    assert_eq!(decode.array::<u16>(2, "toy vertices").unwrap().len(), 0);
    assert_eq!(bytes.used(), 9);

    assert!(decode.count_geometry(2, 4).is_err());
    decode.count_geometry(2, 3).unwrap();
    decode.count_image_bytes(3).unwrap();
    assert_eq!(bytes.used(), 9);
    assert!(decode.charge_image_bytes(4).is_err());
    decode.charge_image_bytes(3).unwrap();
    assert_eq!(bytes.used(), 12);

    let ample = SharedByteBudget::new(u64::MAX);
    let decode = DecodeBudget::new(limits, ample.clone());
    assert!(matches!(
        decode
            .array::<u8>(usize::MAX, "overflow array")
            .unwrap_err()
            .kind(),
        ImportErrorKind::Allocation {
            resource: "overflow array",
            ..
        }
    ));
    assert_eq!(ample.used(), 0);
}

#[test]
fn uri_origins_resolve_offline_and_through_memory_asset_io() {
    let origin =
        AssetPath::new("https://cdn.example.test/models/item/model.toy?v=1#preview").unwrap();
    let expected =
        AssetPath::new("https://cdn.example.test/models/texture%20one.png?v=2#pixel").unwrap();
    let reference = "../texture%20one.png?v=2#pixel";
    let other_reference = "//other.example.test/texture.png";
    let bytes: SharedBytes = SharedBytes::from(&b"m"[..]);
    let case = importer({
        let bytes = bytes.clone();
        let expected = expected.clone();
        move |ctx| {
            assert!(SharedBytes::ptr_eq(
                &bytes,
                &ctx.primary_shared_bytes().unwrap()
            ));
            assert_eq!(ctx.read_primary_range(0, 1)?, b"m");
            let origin = ctx.source_path().clone();
            assert_eq!(ctx.resolve_reference(&origin, reference)?, expected);
            assert!(ctx.resolve_reference(&origin, other_reference).is_err());
            assert!(matches!(
                ctx.open_relative(&origin, reference)
                    .unwrap_err()
                    .io_error(),
                Some(IoError::NoBackend)
            ));
            Ok(())
        }
    });
    case.read_shared_bytes(origin.as_str(), bytes.clone())
        .unwrap();

    let mut io = MemoryAssetIo::new();
    io.insert(origin.clone(), bytes);
    let aliased = AssetPath::new(
        "https://cdn.example.test/models/./textures/%2e%2e/texture%20one.png?v=2#pixel",
    )
    .unwrap();
    io.insert(aliased, SharedBytes::from(&b"texture"[..]));
    let report = importer(move |ctx| {
        let origin = ctx.source_path().clone();
        assert_eq!(ctx.resolve_reference(&origin, reference)?, expected);
        assert_eq!(
            ctx.resolve_reference(&origin, other_reference)?.as_str(),
            "https://other.example.test/texture.png"
        );
        assert_eq!(
            ctx.read_relative(&origin, reference)?.1.as_ref(),
            b"texture"
        );
        Ok(())
    })
    .read_asset(&io, &origin)
    .unwrap();
    assert_eq!(report.loaded_assets().count(), 2);
    assert_eq!(
        origin
            .resolve_uri_relative("//other.test/a/../file.bin")
            .unwrap()
            .as_str(),
        "https://other.test/file.bin"
    );
    assert_eq!(
        origin.resolve_uri_relative("#new").unwrap().as_str(),
        "https://cdn.example.test/models/item/model.toy?v=1#new"
    );
    assert_eq!(
        origin.resolve_uri_relative("bad%xy.bin"),
        Err(PathError::InvalidUri)
    );
    assert_eq!(
        origin.resolve_from_file("side.bin"),
        Err(PathError::RelativeToUri)
    );
}

#[test]
fn bounded_data_uri_decode_handles_escaped_base64_and_exact_lengths() {
    let escaped = split_data_uri("data:text/plain;base64,%5A%67%3D%3d#debug").unwrap();
    assert_eq!(data_uri_byte_len(&escaped).unwrap(), 1);
    assert_eq!(
        decode_data_uri(&escaped, 1, ImportMode::Strict).unwrap(),
        b"f"
    );
    let unpadded = split_data_uri("data:;base64,Zm8").unwrap();
    assert_eq!(
        decode_data_uri(&unpadded, 2, ImportMode::Lenient).unwrap(),
        b"fo"
    );
    assert!(decode_data_uri(&unpadded, 2, ImportMode::Strict).is_err());
    assert!(matches!(
        decode_data_uri(&unpadded, 1, ImportMode::Lenient)
            .unwrap_err()
            .kind(),
        ImportErrorKind::LimitExceeded {
            resource: "data URI bytes",
            actual: 2,
            maximum: 1
        }
    ));
    let plain = split_data_uri("data:,A%20+%252f#ignored").unwrap();
    assert_eq!(data_uri_byte_len(&plain).unwrap(), 6);
    assert_eq!(
        decode_data_uri(&plain, 6, ImportMode::Strict).unwrap(),
        b"A +%2f"
    );
    let malformed = split_data_uri("data:,%ge").unwrap();
    assert!(data_uri_byte_len(&malformed).is_err());
    assert!(matches!(
        decode_data_uri(&malformed, 0, ImportMode::Strict)
            .unwrap_err()
            .kind(),
        ImportErrorKind::LimitExceeded {
            resource: "encoded data URI bytes",
            actual: 3,
            maximum: 0
        }
    ));
}

#[test]
fn recovery_preserves_the_source_location_in_both_modes() {
    let path = AssetPath::new("model.toy").unwrap();
    let location = |path| {
        SourceLocation::new(path)
            .with_line(2)
            .with_column(3)
            .with_byte_span(5..8)
    };
    let import = importer(move |ctx| {
        let source = location(ctx.source_path().clone());
        ctx.recover("toy.field", "skipped field", Some(source))
    });
    let lenient = import.read_bytes(path.as_str(), b"m").unwrap();
    assert_eq!(lenient.diagnostics[0].severity, Severity::Warning);
    assert_eq!(lenient.diagnostics[0].code, "toy.field");
    assert_eq!(
        lenient.diagnostics[0].location,
        Some(location(path.clone()))
    );
    let strict = import
        .with_mode(ImportMode::Strict)
        .read_bytes(path.as_str(), b"m")
        .unwrap_err();
    assert!(matches!(strict.kind(), ImportErrorKind::InvalidData { .. }));
    assert_eq!(strict.location(), Some(&location(path)));
}
