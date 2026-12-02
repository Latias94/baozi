use baozi_core::SharedBytes;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use baozi_core::Scene;
use baozi_import::io::ObservingAssetIo;
use baozi_import::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, AssetStream, Diagnostic, FormatImporter,
    FormatInfo, ImportContext, ImportError, ImportLimits, Importer, IoError, MatchConfidence,
    ObservedAsset, ProbeInput, SourceLocation,
};

const FORMAT: FormatInfo = FormatInfo::new("observed", "Observed assets", &["asset"]);

fn path(name: &str) -> AssetPath {
    AssetPath::new(name).unwrap()
}

struct Backend<F>(F);

impl<F: Fn(&AssetPath) -> Result<AssetHandle, IoError> + Send + Sync> AssetIo for Backend<F> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.0(path)
    }
}

struct Plugin<F>(F);

impl<F: Fn(&mut ImportContext<'_>) -> Result<Scene, ImportError> + Send + Sync + 'static>
    FormatImporter for Plugin<F>
{
    fn info(&self) -> FormatInfo {
        FORMAT
    }

    fn can_read(&self, _: &ProbeInput<'_>) -> MatchConfidence {
        MatchConfidence::High
    }

    fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        self.0(context)
    }
}

#[test]
fn failures_preserve_the_format_diagnostics_and_first_seen_asset_order() {
    let io = Backend(|asset: &AssetPath| match asset.as_str() {
        "models/model.asset" => Ok(AssetHandle::Bytes(SharedBytes::from(&b"primary"[..]))),
        "models/bad.png" => Err(io::Error::from(io::ErrorKind::PermissionDenied).into()),
        _ => Err(io::Error::from(io::ErrorKind::NotFound).into()),
    });
    let importer = Importer::default().with_format(Plugin(|ctx: &mut ImportContext<'_>| {
        let origin = ctx.source_path().clone();
        assert!(
            ctx.read_relative(&origin, "missing.mtl")
                .unwrap_err()
                .is_not_found()
        );
        ctx.warn(Diagnostic::warning(
            "test.optional",
            "optional library missing",
        ));
        ctx.read_relative(&origin, "bad.png")?;
        Ok(Scene::new())
    }));
    let error = importer
        .read_asset(&io, &path("models/model.asset"))
        .unwrap_err();
    assert_eq!(error.format(), Some(FORMAT));
    assert_eq!(error.code(), "io.permission_denied");
    assert_eq!(error.asset_path(), Some(&path("models/bad.png")));
    assert_eq!(error.diagnostics()[0].code, "test.optional");
    assert_eq!(
        error.observed_assets(),
        [
            ObservedAsset::new(path("models/model.asset"), AssetObservation::loaded(7)),
            ObservedAsset::new(path("models/missing.mtl"), AssetObservation::Missing),
            ObservedAsset::new(path("models/bad.png"), AssetObservation::Failed),
        ]
    );
    assert!(std::mem::size_of::<ImportError>() <= 24);
}

#[test]
fn a_propagated_sidecar_parse_error_marks_the_loaded_sidecar_failed() {
    let io = Backend(|asset: &AssetPath| match asset.as_str() {
        "models/model.asset" => Ok(AssetHandle::Bytes(b"model".as_slice().into())),
        "models/materials.mtl" => Ok(AssetHandle::Bytes(b"broken mtl".as_slice().into())),
        _ => Err(io::Error::from(io::ErrorKind::NotFound).into()),
    });
    let root = path("models/model.asset");
    let sidecar = path("models/materials.mtl");
    let error = Importer::default()
        .with_format(Plugin(|ctx: &mut ImportContext<'_>| {
            let (path, bytes) = ctx.read_relative(&ctx.source_path().clone(), "materials.mtl")?;
            assert_eq!(bytes.as_ref(), b"broken mtl");
            Err(ImportError::invalid_at(
                "malformed material",
                SourceLocation::new(path),
            ))
        }))
        .read_asset(&io, &root)
        .unwrap_err();
    assert_eq!(error.asset_path(), Some(&sidecar));
    assert_eq!(
        error.observed_assets(),
        [
            ObservedAsset::new(root, AssetObservation::loaded(5)),
            ObservedAsset::new(sidecar, AssetObservation::Failed),
        ]
    );
}

#[test]
fn successful_retry_replaces_a_failed_status_without_reordering_assets() {
    let attempts = AtomicUsize::new(0);
    let io = Backend(|asset: &AssetPath| match asset.as_str() {
        "model.asset" => Ok(AssetHandle::Bytes(SharedBytes::from(&b"m"[..]))),
        "retry.bin" if attempts.fetch_add(1, Ordering::Relaxed) != 0 => {
            Ok(AssetHandle::Bytes(SharedBytes::from(&b"r"[..])))
        }
        "retry.bin" => Err(IoError::LimitExceeded {
            resource: "test bytes",
            actual: 2,
            maximum: 1,
        }),
        _ => Err(io::Error::from(io::ErrorKind::NotFound).into()),
    });
    let report = Importer::default()
        .with_limits(ImportLimits::default().with_max_files(2))
        .with_format(Plugin(|ctx: &mut ImportContext<'_>| {
            let origin = ctx.source_path().clone();
            assert!(ctx.read_relative(&origin, "retry.bin").is_err());
            for name in ["first.bin", "second.bin", "./first.bin"] {
                assert!(ctx.read_relative(&origin, name).unwrap_err().is_not_found());
            }
            ctx.read_relative(&origin, "./retry.bin")?;
            Ok(Scene::new())
        }))
        .read_asset(&io, &path("model.asset"))
        .unwrap();
    assert_eq!(
        report
            .loaded_assets()
            .map(AssetPath::as_str)
            .collect::<Vec<_>>(),
        ["model.asset", "retry.bin"]
    );
    assert_eq!(
        report
            .missing_assets()
            .map(AssetPath::as_str)
            .collect::<Vec<_>>(),
        ["first.bin", "second.bin"]
    );
    assert_eq!(report.failed_assets().count(), 0);
    assert_eq!(
        report.observed_assets[1].status,
        AssetObservation::loaded(1)
    );
}

#[test]
fn missing_primary_is_reported_before_format_selection() {
    let io = Backend(|_: &AssetPath| Err(io::Error::from(io::ErrorKind::NotFound).into()));
    let primary = path("model.asset");
    let error = Importer::default().read_asset(&io, &primary).unwrap_err();
    assert_eq!(error.format(), None);
    assert_eq!(error.asset_path(), Some(&primary));
    assert_eq!(
        error.observed_assets(),
        [ObservedAsset::new(primary, AssetObservation::Missing)]
    );
}

#[test]
fn primary_failures_keep_the_asset_path_when_observation_budget_is_zero() {
    let io = Backend(|_: &AssetPath| Err(io::Error::from(io::ErrorKind::NotFound).into()));
    let primary = path("model.asset");
    let importer = Importer::default().with_limits(
        ImportLimits::default()
            .with_max_asset_observation_bytes(0)
            .with_max_file_bytes(0),
    );
    let missing = importer.read_asset(&io, &primary).unwrap_err();
    assert!(missing.is_not_found());
    let oversized = importer.read_bytes(primary.as_str(), b"data").unwrap_err();
    assert_eq!(oversized.code(), "import.limit_exceeded");
    for error in [missing, oversized] {
        assert_eq!(error.asset_path(), Some(&primary));
        assert!(error.observed_assets().is_empty());
    }
}

#[test]
fn streaming_reads_report_original_bytes_offsets_and_open_identity() {
    let expected = b"pack my box with five dozen liquor jugs";
    let events = Arc::new(Mutex::new(Vec::new()));
    let io = ObservingAssetIo::with_read_events(
        Backend(|_: &AssetPath| Ok(AssetHandle::Stream(Box::new(Cursor::new(expected))))),
        {
            let events = events.clone();
            move |event| {
                assert_eq!(event.path.as_str(), "model.asset");
                events
                    .lock()
                    .unwrap()
                    .push((event.open_id, event.offset, event.bytes.to_vec()));
            }
        },
    );
    let primary = path("model.asset");
    for _ in 0..2 {
        let AssetHandle::Stream(mut stream) = io.open(&primary).unwrap() else {
            panic!("expected a stream")
        };
        let mut header = [0; 9];
        stream.read_exact(&mut header).unwrap();
        stream.seek(SeekFrom::Start(0)).unwrap();
        let mut complete = Vec::new();
        stream.read_to_end(&mut complete).unwrap();
        assert_eq!(complete, expected);
    }
    let events = events.lock().unwrap();
    let opens: Vec<_> = events.chunk_by(|left, right| left.0 == right.0).collect();
    assert_eq!(opens.len(), 2);
    for read in opens {
        assert_eq!(read[0].1, 0);
        assert_eq!(read[0].2, expected[..9]);
        let mut offset = 0;
        for (_, start, bytes) in &read[1..] {
            assert_eq!(*start, offset as u64);
            assert_eq!(bytes, &expected[offset..offset + bytes.len()]);
            offset += bytes.len();
        }
        assert_eq!(offset, expected.len());
    }
}

#[test]
fn a_failed_read_invalidates_the_cached_observation_offset() {
    struct MovingError(Cursor<&'static [u8]>);

    impl Read for MovingError {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0.position() == 1 {
                self.0.set_position(3);
                return Err(io::Error::other("backend moved before returning an error"));
            }
            self.0.read(buffer)
        }
    }

    impl Seek for MovingError {
        fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
            self.0.seek(target)
        }
    }

    impl AssetStream for MovingError {}

    let observations = Arc::new(Mutex::new(Vec::new()));
    let io = ObservingAssetIo::with_read_events(
        Backend(|_: &AssetPath| {
            Ok(AssetHandle::Stream(Box::new(MovingError(Cursor::new(
                b"abcd",
            )))))
        }),
        {
            let observations = observations.clone();
            move |event| {
                observations
                    .lock()
                    .unwrap()
                    .push((event.offset, event.bytes[0]))
            }
        },
    );
    let AssetHandle::Stream(mut stream) = io.open(&path("data")).unwrap() else {
        panic!("expected stream");
    };
    let mut byte = [0];
    stream.read_exact(&mut byte).unwrap();
    stream.read_exact(&mut byte).unwrap_err();
    stream.read_exact(&mut byte).unwrap();
    assert_eq!(*observations.lock().unwrap(), [(0, b'a'), (3, b'd')]);
}
