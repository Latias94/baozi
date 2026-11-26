use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_core::{Node, NodeId, Scene};
use baozi_import::*;

#[test]
fn path_normalization_keeps_relative_origins_and_opaque_uris() {
    let path = AssetPath::new("textures//./nested/~/color.bin").unwrap();
    assert_eq!(path.as_str(), "textures/nested/~/color.bin");
    assert_eq!(
        path.resolve_from_file("../../normal.bin").unwrap().as_str(),
        "textures/normal.bin"
    );
    assert!(path.resolve_from_file("../../../../outside.bin").is_err());
    assert!(AssetPath::new("a\0b").is_err());
    let uri = "https://catalog.example/a//../b.gltf?download=1";
    assert_eq!(AssetPath::new(uri).unwrap().as_str(), uri);
}

struct Named;
impl FormatImporter for Named {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "named",
            name: "Named scene",
            extensions: &["toy"],
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let mut scene = Scene::default();
        if let Some(option) = ctx.option::<Name>() {
            scene.name = Some(option.0.clone());
        }
        Ok(scene)
    }
}

struct Name(String);

fn importer(reader: impl FormatImporter) -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(reader).unwrap();
    Importer::new(formats)
}

#[test]
fn custom_plugins_receive_typed_options() {
    let report = importer(Named)
        .with_option(Name("sample".into()))
        .read_bytes("model.TOY", b"ignored")
        .unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("sample"));
    assert_eq!(report.format.id, "named");
    assert!(std::mem::size_of::<ImportError>() <= 24);
}

struct CountingStream {
    inner: Cursor<Vec<u8>>,
    bytes_read: Arc<AtomicUsize>,
}
impl Read for CountingStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buf)?;
        self.bytes_read.fetch_add(count, Ordering::Relaxed);
        Ok(count)
    }
}
impl Seek for CountingStream {
    fn seek(&mut self, at: SeekFrom) -> io::Result<u64> {
        self.inner.seek(at)
    }
}
impl AssetStream for CountingStream {
    fn len_hint(&self) -> Option<u64> {
        Some(1)
    }
}

struct CountingIo(Arc<AtomicUsize>);
impl AssetIo for CountingIo {
    fn open(&self, _: &AssetPath) -> Result<AssetHandle, IoError> {
        let mut bytes = vec![0; 128 * 1024];
        bytes[0] = 42;
        bytes[100000] = 200;
        Ok(AssetHandle::Stream(Box::new(CountingStream {
            inner: Cursor::new(bytes),
            bytes_read: self.0.clone(),
        })))
    }
}

struct Probe(&'static str, MatchConfidence);
impl FormatImporter for Probe {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: self.0,
            name: self.0,
            extensions: &[],
        }
    }
    fn can_read(&self, header: &[u8], _: Option<&str>) -> MatchConfidence {
        assert!(header.len() <= 4096);
        if header.first() == Some(&42) {
            self.1
        } else {
            MatchConfidence::None
        }
    }
    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let AssetHandle::Stream(mut stream) = ctx.open_primary()? else {
            panic!("expected stream")
        };
        let mut value = [0u8];
        stream.read_exact(&mut value).unwrap();
        assert_eq!(value[0], 42);
        stream.seek(SeekFrom::Start(100000)).unwrap();
        stream.read_exact(&mut value).unwrap();
        assert_eq!(value[0], 200);
        Ok(Scene::default())
    }
}

#[test]
fn probing_uses_the_seekable_length_and_ranks_or_rejects_ties() {
    let bytes_read = Arc::new(AtomicUsize::new(0));
    let io = CountingIo(bytes_read.clone());
    let path = AssetPath::new("model.bin").unwrap();
    let mut formats = FormatRegistry::new();
    formats
        .register(Probe("weak", MatchConfidence::Low))
        .unwrap();
    formats
        .register(Probe("strong", MatchConfidence::High))
        .unwrap();
    let report = Importer::new(formats).read_asset(&io, &path).unwrap();
    assert_eq!(report.format.id, "strong");
    assert_eq!(bytes_read.load(Ordering::Relaxed), 4098);
    let mut formats = FormatRegistry::new();
    formats
        .register(Probe("first", MatchConfidence::High))
        .unwrap();
    formats
        .register(Probe("second", MatchConfidence::High))
        .unwrap();
    let error = Importer::new(formats).read_asset(&io, &path).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::AmbiguousFormat(_)));
}

struct Resources;
impl FormatImporter for Resources {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "resources",
            name: "Resources",
            extensions: &["toy"],
        }
    }
    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let origin = ctx.source_path().clone();
        let primary = ctx.read_primary()?;
        assert!(Arc::ptr_eq(&primary, &ctx.read_primary()?));
        let (meta, first) = ctx.read_relative(&origin, "material/one.mtl")?;
        let (_, second) = ctx.read_relative(&origin, "material//./one.mtl")?;
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(&*ctx.read_relative(&meta, "../paint.bin")?.1, b"paint");
        ctx.warn(Diagnostic::warning("test", "first warning"));
        ctx.warn(Diagnostic::warning("test", "second warning"));
        Ok(Scene {
            roots: vec![NodeId(0)],
            nodes: vec![Node::default()],
            ..Default::default()
        })
    }
}

#[test]
fn resources_share_memory_and_charge_each_opened_path_once() {
    let primary = AssetPath::new("bundle/model.toy").unwrap();
    let shared: Arc<[u8]> = Arc::from(&b"asset"[..]);
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), shared.clone());
    io.insert(
        AssetPath::new("bundle/material/one.mtl").unwrap(),
        Arc::from(&b"mtl"[..]),
    );
    io.insert(
        AssetPath::new("bundle/paint.bin").unwrap(),
        Arc::from(&b"paint"[..]),
    );
    let AssetHandle::Bytes(opened) = io.open(&primary).unwrap() else {
        panic!("expected memory bytes")
    };
    assert!(Arc::ptr_eq(&opened, &shared));
    let limits = ImportLimits {
        max_file_bytes: 5,
        max_total_bytes: 13,
        max_files: 3,
        max_diagnostics: 1,
        ..Default::default()
    };
    let report = importer(Resources)
        .with_limits(limits)
        .read_asset(&io, &primary)
        .unwrap();
    assert_eq!(report.loaded_assets.len(), 3);
    assert_eq!(report.diagnostics.len(), 1);
    for limits in [
        ImportLimits {
            max_file_bytes: 4,
            ..limits
        },
        ImportLimits {
            max_total_bytes: 12,
            ..limits
        },
        ImportLimits {
            max_files: 2,
            ..limits
        },
        ImportLimits {
            max_nodes: 0,
            ..limits
        },
    ] {
        assert!(matches!(
            importer(Resources)
                .with_limits(limits)
                .read_asset(&io, &primary)
                .unwrap_err()
                .kind(),
            ImportErrorKind::LimitExceeded { .. }
        ));
    }
}

#[test]
fn cancellation_from_progress_stops_import() {
    let cancel = CancellationToken::new();
    let caller = cancel.clone();
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    let error = importer(Named)
        .with_cancellation(cancel)
        .with_progress(move |event| {
            count.fetch_add(1, Ordering::Relaxed);
            assert!(!event.stage.is_empty());
            caller.cancel();
        })
        .read_bytes("model.toy", b"")
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(seen.load(Ordering::Relaxed), 1);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn filesystem_stream_keeps_io_errors_and_resolves_nested_sidecars() {
    let root = std::env::temp_dir().join(format!("baozi-v2-io-{}", std::process::id()));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    std::fs::create_dir(&root).unwrap();
    let _cleanup = Cleanup(root.clone());
    let bundle = root.join("bundle");
    std::fs::create_dir_all(bundle.join("material")).unwrap();
    std::fs::write(bundle.join("model.toy"), b"asset").unwrap();
    std::fs::write(bundle.join("material/one.mtl"), b"mtl").unwrap();
    std::fs::write(bundle.join("paint.bin"), b"paint").unwrap();
    std::fs::write(root.join("outside.bin"), b"outside").unwrap();

    let path = AssetPath::new("model.toy").unwrap();
    let io = FsAssetIo::new(&bundle);
    let AssetHandle::Stream(mut stream) = io.open(&path).unwrap() else {
        panic!("expected filesystem stream")
    };
    stream.seek(SeekFrom::Start(2)).unwrap();
    let mut contents = [0; 2];
    stream.read_exact(&mut contents).unwrap();
    assert_eq!(contents, *b"se");
    assert!(
        matches!(io.open(&AssetPath::new("absent").unwrap()), Err(IoError::Io(error)) if error.kind() == io::ErrorKind::NotFound)
    );
    assert!(io.resolve(&path, "../outside.bin").is_err());
    let result = importer(Resources).read_asset(&io, &path).unwrap();
    assert_eq!(result.loaded_assets.len(), 3);
    let denied = FsAssetIo::new(&bundle).with_policy(ExternalRefPolicy::Deny);
    assert!(denied.open(&path).is_ok());
    assert!(matches!(
        denied.resolve(&path, "paint.bin"),
        Err(IoError::ExternalDenied)
    ));
    let unrestricted = FsAssetIo::new(&bundle).with_policy(ExternalRefPolicy::Unrestricted);
    let outside = unrestricted.resolve(&path, "../outside.bin").unwrap();
    assert!(unrestricted.open(&outside).is_ok());

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("outside.bin"), bundle.join("linked.bin")).unwrap();
        assert!(matches!(
            io.open(&AssetPath::new("linked.bin").unwrap()),
            Err(IoError::OutsideRoot)
        ));
        let error = importer(Resources)
            .read_file(bundle.join(r"material\one.mtl"))
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    }
}
