use baozi_core::SharedBytes;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_core::{Image, ImageData, LogicalMesh, Node, NodeId, Primitive, Scene, TopologyKind};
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
    let uri = "https://catalog.example/a//../b.gltf?path=/../#/.";
    assert_eq!(
        AssetPath::new(uri).unwrap().as_str(),
        "https://catalog.example/a/b.gltf?path=/../#/."
    );
    let opaque = "data:/a/../b";
    assert_eq!(AssetPath::new(opaque).unwrap().as_str(), opaque);
}

struct Named;
impl FormatImporter for Named {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("named", "Named scene", &["toy"])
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

impl ImportOption for Name {}

fn importer(reader: impl FormatImporter) -> Importer {
    let mut importer = Importer::default();
    importer.register(reader).unwrap();
    importer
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

#[test]
fn per_call_options_override_defaults_on_a_shared_importer() {
    let importer = Arc::new(
        importer(Named).with_options(ImportOptions::default().with_option(Name("default".into()))),
    );
    let defaults = importer.options().clone();
    assert!(std::ptr::eq(
        importer.option::<Name>().unwrap(),
        defaults.option::<Name>().unwrap()
    ));

    let events = Arc::new(AtomicUsize::new(0));
    let call_events = events.clone();
    let options = defaults
        .with_format_id("named")
        .with_mode(ImportMode::Strict)
        .with_option(Name("per call".into()))
        .with_progress(move |_| {
            call_events.fetch_add(1, Ordering::Relaxed);
        });
    assert!(Arc::ptr_eq(
        &options.shared_progress().unwrap(),
        &options.clone().shared_progress().unwrap()
    ));
    let path = AssetPath::new("model").unwrap();
    let bytes = SharedBytes::from(&b"asset"[..]);
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), bytes.clone());
    let report = importer
        .read_bytes_with(path.as_str(), &bytes, &options)
        .unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("per call"));
    assert_eq!(report.format.id, "named");
    assert_eq!(
        importer
            .read_shared_bytes_with(path.as_str(), bytes.clone(), &options)
            .unwrap(),
        report
    );
    assert_eq!(
        importer.read_asset_with(&io, &path, &options).unwrap(),
        report
    );
    let default_report = importer.read_bytes("model.TOY", &bytes).unwrap();
    assert_eq!(default_report.scene.name.as_deref(), Some("default"));
    assert_eq!(importer.mode(), ImportMode::Lenient);
    assert_eq!(importer.format_id(), None);
    assert_eq!(options.format_id(), Some("named"));
    assert_eq!(events.load(Ordering::Relaxed), 9);
    let error = importer.read_bytes(path.as_str(), &bytes).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::UnknownFormat(source) if source == &path));

    let token = CancellationToken::new();
    token.cancel();
    let error = importer
        .read_asset_with(&io, &path, &options.with_cancellation(token))
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert!(!importer.cancellation().is_cancelled());
}

#[test]
fn default_scene_discovery_does_not_import_the_asset() {
    let importer = importer(ReadCase(|_| panic!("scene discovery must not import")));
    let path = AssetPath::new("model.TOY").unwrap();
    let expected = [SceneSummary::new(0, None, true)];
    assert_eq!(
        importer.list_scenes_bytes(path.as_str(), b"asset").unwrap(),
        expected
    );
    assert_eq!(
        importer
            .list_scenes_shared_bytes(path.as_str(), SharedBytes::from(&b"asset"[..]))
            .unwrap(),
        expected
    );
    let bytes_read = Arc::new(AtomicUsize::new(0));
    let io = CountingIo(bytes_read.clone());
    assert_eq!(importer.list_scenes_asset(&io, &path).unwrap(), expected);
    assert_eq!(bytes_read.load(Ordering::Relaxed), 4096);

    let options = ImportOptions::new().with_format_id("named");
    for scenes in [
        importer.list_scenes_bytes_with("model", b"asset", &options),
        importer.list_scenes_shared_bytes_with("model", SharedBytes::from(&b"asset"[..]), &options),
        importer.list_scenes_asset_with(&io, &AssetPath::new("model").unwrap(), &options),
    ] {
        assert_eq!(scenes.unwrap(), expected);
    }
    assert_eq!(bytes_read.load(Ordering::Relaxed), 4096);
}

struct DependencyCatalog;

impl FormatImporter for DependencyCatalog {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("dependency-catalog", "Dependency catalog", &["toy"])
    }

    fn import(&self, _: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        panic!("dependency discovery must not import")
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let bytes = ctx.read_primary()?;
        let reference = std::str::from_utf8(&bytes)
            .map_err(|error| ImportError::invalid_data(error.to_string()))?;
        if reference.is_empty() {
            ctx.recover(
                "catalog.empty_reference",
                "empty dependency reference",
                None,
            )?;
            return Ok(Vec::new());
        }
        Ok(vec![AssetDependency::new(
            reference,
            Some(ctx.source_path().resolve_from_file(reference)?),
            DependencyKind::Image,
            true,
        )])
    }
}

#[test]
fn dependency_discovery_uses_the_catalog_without_importing_or_requiring_sidecars() {
    let importer = importer(DependencyCatalog);
    let path = AssetPath::new("bundle/model.toy").unwrap();
    let bytes = b"textures/paint.bin";
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), &bytes[..]);
    let expected = [AssetDependency::new(
        "textures/paint.bin",
        Some(AssetPath::new("bundle/textures/paint.bin").unwrap()),
        DependencyKind::Image,
        true,
    )];
    assert_eq!(
        importer
            .list_dependencies_bytes(path.as_str(), bytes)
            .unwrap(),
        expected
    );
    assert_eq!(
        importer
            .list_dependencies_shared_bytes(path.as_str(), bytes.as_slice().into())
            .unwrap(),
        expected
    );
    assert_eq!(
        importer.list_dependencies_asset(&io, &path).unwrap(),
        expected
    );

    let path = AssetPath::new("bundle/model").unwrap();
    let shared = SharedBytes::from(bytes.as_slice());
    io.insert(path.clone(), shared.clone());
    let options = ImportOptions::new().with_format_id("dependency-catalog");
    for dependencies in [
        importer.list_dependencies_bytes_with(path.as_str(), bytes, &options),
        importer.list_dependencies_shared_bytes_with(path.as_str(), shared, &options),
        importer.list_dependencies_asset_with(&io, &path, &options),
    ] {
        assert_eq!(dependencies.unwrap(), expected);
    }
}

#[test]
fn discovery_uses_per_call_recovery_mode() {
    let importer = importer(DependencyCatalog);
    let path = "model.toy";
    assert!(
        importer
            .list_dependencies_bytes(path, b"")
            .unwrap()
            .is_empty()
    );
    let error = importer
        .list_dependencies_bytes_with(
            path,
            b"",
            &ImportOptions::new().with_mode(ImportMode::Strict),
        )
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message == "empty dependency reference")
    );
    assert_eq!(importer.mode(), ImportMode::Lenient);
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
        FormatInfo::new(self.0, self.0, &[])
    }
    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        assert_eq!(probe.header.len(), 4096);
        assert_eq!(probe.extension_hint, Some("bin"));
        assert_eq!(probe.total_len, Some(128 * 1024));
        if probe.header.first() == Some(&42) {
            self.1
        } else {
            MatchConfidence::None
        }
    }
    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        assert_eq!(ctx.primary_len(), 128 * 1024);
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

    fn list_scenes(&self, _ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError> {
        Ok(vec![SceneSummary::new(0, Some(self.0.into()), true)])
    }
}

#[test]
fn probe_helpers_use_only_the_prefix_and_report_ranked_candidates() {
    let reads = Arc::new(AtomicUsize::new(0));
    let io = CountingIo(reads.clone());
    let path = AssetPath::new("model.BIN").unwrap();
    let import = importer(Probe("weak", MatchConfidence::Low))
        .with_format(Probe("strong", MatchConfidence::High))
        .with_format(Probe("other-weak", MatchConfidence::Low))
        .with_format(Named)
        .with_format_id("named");

    assert!(import.supports_extension(".TOY"));
    assert!(!import.supports_extension("model.toy"));
    assert!(!import.supports_extension(""));
    let from_stream = import.probe_asset(&io, &path).unwrap();
    assert_eq!(reads.load(Ordering::Relaxed), 4096);
    let mut bytes = vec![0; 128 * 1024];
    bytes[0] = 42;
    let from_bytes = import.probe_bytes(path.as_str(), &bytes).unwrap();
    assert_eq!(from_stream, from_bytes);
    assert_eq!(from_bytes.format.id, "strong");
    assert_eq!(from_bytes.confidence, ProbeConfidence::High);
    let candidates: Vec<_> = from_bytes
        .candidates
        .iter()
        .map(|(format, _)| format.id)
        .collect();
    assert_eq!(candidates, ["strong", "weak", "other-weak"]);

    let import = import.with_format(Probe("tie", MatchConfidence::High));
    let error = import.probe_bytes(path.as_str(), &bytes).unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::AmbiguousFormat(ids) if ids == &["strong", "tie"])
    );
    bytes[0] = 0;
    let error = import.probe_bytes(path.as_str(), &bytes).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::UnknownFormat(unknown) if *unknown == path));

    let token = CancellationToken::new();
    let cancel = token.clone();
    let import = import.with_cancellation(token).with_progress(move |event| {
        assert_eq!(event.stage, "probe");
        cancel.cancel();
    });
    let error = import.probe_asset(&io, &path).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(reads.load(Ordering::Relaxed), 4096);
    let error = import.probe_bytes(path.as_str(), &bytes).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[test]
fn probing_uses_the_seekable_length_and_ranks_or_rejects_ties() {
    let bytes_read = Arc::new(AtomicUsize::new(0));
    let io = CountingIo(bytes_read.clone());
    let path = AssetPath::new("model.BIN").unwrap();
    let mut formats = FormatRegistry::new();
    formats
        .register(Probe("weak", MatchConfidence::Low))
        .unwrap();
    formats
        .register(Probe("strong", MatchConfidence::High))
        .unwrap();
    let importer = Importer::new(formats);
    let report = importer.read_asset(&io, &path).unwrap();
    assert_eq!(report.format.id, "strong");
    assert_eq!(bytes_read.load(Ordering::Relaxed), 4098);
    let scenes = importer.list_scenes_asset(&io, &path).unwrap();
    assert_eq!(scenes[0].name.as_deref(), Some("strong"));
    let mut formats = FormatRegistry::new();
    formats
        .register(Probe("first", MatchConfidence::High))
        .unwrap();
    formats
        .register(Probe("second", MatchConfidence::High))
        .unwrap();
    let mut importer = Importer::new(formats);
    let duplicate = importer
        .register(Probe("second", MatchConfidence::None))
        .unwrap_err();
    assert!(matches!(
        duplicate.kind(),
        ImportErrorKind::DuplicateFormat("second")
    ));
    for error in [
        importer.read_asset(&io, &path).unwrap_err(),
        importer.list_scenes_asset(&io, &path).unwrap_err(),
    ] {
        assert!(
            matches!(error.kind(), ImportErrorKind::AmbiguousFormat(ids) if ids == &["first", "second"])
        );
    }

    let read_before_forcing = bytes_read.load(Ordering::Relaxed);
    let importer = importer.with_format_id("first");
    let scenes = importer.list_scenes_asset(&io, &path).unwrap();
    assert_eq!(scenes[0].name.as_deref(), Some("first"));
    let options = ImportOptions::new().with_format_id("second");
    let report = importer.read_asset_with(&io, &path, &options).unwrap();
    assert_eq!(report.format.id, "second");
    let scenes = importer
        .list_scenes_asset_with(&io, &path, &options)
        .unwrap();
    assert_eq!(scenes[0].name.as_deref(), Some("second"));
    assert_eq!(importer.format_id(), Some("first"));
    assert_eq!(bytes_read.load(Ordering::Relaxed), read_before_forcing + 2);
    let inferred = importer.options().clone().without_format_id();
    let error = importer
        .list_scenes_asset_with(&io, &path, &inferred)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::AmbiguousFormat(_)));

    let mut importer = importer.with_options(ImportOptions::new());
    let previous = importer
        .registry_mut()
        .replace(Probe("first", MatchConfidence::Low))
        .unwrap();
    assert_eq!(previous.info().id, "first");
    assert_eq!(
        importer
            .registry()
            .formats()
            .map(|info| info.id)
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(importer.read_asset(&io, &path).unwrap().format.id, "second");

    let replaced = importer.with_format(Probe("second", MatchConfidence::None));
    assert_eq!(replaced.read_asset(&io, &path).unwrap().format.id, "first");
    let mut importer = replaced.with_format(Named);
    let removed = importer.registry_mut().unregister("first").unwrap();
    assert_eq!(removed.info().id, "first");
    assert!(importer.registry().get("first").is_none());
    assert_eq!(importer.registry().get("named").unwrap().info().id, "named");
    let importer = importer.with_format_id(String::from("named"));
    assert_eq!(importer.format_id(), Some("named"));
    assert_eq!(
        importer.read_bytes("model", b"asset").unwrap().format.id,
        "named"
    );
    assert_eq!(
        importer.list_scenes_bytes("model", b"asset").unwrap(),
        [SceneSummary::new(0, None, true)]
    );
}

struct Resources;
impl FormatImporter for Resources {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("resources", "Resources", &["toy"])
    }
    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let origin = ctx.source_path().clone();
        let primary = ctx.read_primary()?;
        assert!(SharedBytes::ptr_eq(&primary, &ctx.read_primary()?));
        let (meta, first) = ctx.read_relative(&origin, "material/one.mtl")?;
        let (_, second) = ctx.read_relative(&origin, "material//./one.mtl")?;
        assert!(SharedBytes::ptr_eq(&first, &second));
        assert_eq!(&*ctx.read_relative(&meta, "../paint.bin")?.1, b"paint");
        ctx.warn(Diagnostic::warning("test", "first warning"));
        ctx.warn(Diagnostic::warning("test", "second warning"));
        ctx.warn(Diagnostic::error("test", "dropped error"));
        ctx.warn(Diagnostic::info("test", "final info"));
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
    let shared: SharedBytes = SharedBytes::from(&b"asset"[..]);
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), shared.clone());
    io.insert(
        AssetPath::new("bundle/material/one.mtl").unwrap(),
        SharedBytes::from(&b"mtl"[..]),
    );
    io.insert(
        AssetPath::new("bundle/paint.bin").unwrap(),
        SharedBytes::from(&b"paint"[..]),
    );
    let AssetHandle::Bytes(opened) = io.open(&primary).unwrap() else {
        panic!("expected memory bytes")
    };
    assert!(SharedBytes::ptr_eq(&opened, &shared));
    let limits = ImportLimits::default()
        .with_max_file_bytes(5)
        .with_max_total_bytes(13)
        .with_max_files(3)
        .with_max_diagnostics(1);
    let report = importer(Resources)
        .with_limits(limits)
        .read_asset(&io, &primary)
        .unwrap();
    assert_eq!(report.loaded_assets().count(), 3);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].message, "first warning");
    assert!(report.diagnostics_truncated());
    assert_eq!(
        report.max_dropped_diagnostic_severity(),
        Some(Severity::Error)
    );
    let full = importer(Resources)
        .with_limits(limits.with_max_diagnostics(4))
        .read_asset(&io, &primary)
        .unwrap();
    assert_eq!(full.diagnostics.len(), 4);
    assert!(!full.diagnostics_truncated());
    assert_eq!(full.max_dropped_diagnostic_severity(), None);
    for limits in [
        limits.with_max_file_bytes(4),
        limits.with_max_total_bytes(12),
        limits.with_max_files(2),
        limits.with_max_nodes(0),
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

#[test]
fn memory_and_asset_operations_use_call_options_for_admission_and_selection() {
    let path = AssetPath::new("model.toy").unwrap();
    let bytes_read = Arc::new(AtomicUsize::new(0));
    let io = CountingIo(bytes_read.clone());
    let importer = importer(Named);
    let bytes = SharedBytes::from(&b"asset"[..]);
    let errors = |options: &ImportOptions| {
        [
            importer
                .read_bytes_with(path.as_str(), &bytes, options)
                .unwrap_err(),
            importer
                .read_shared_bytes_with(path.as_str(), bytes.clone(), options)
                .unwrap_err(),
            importer.read_asset_with(&io, &path, options).unwrap_err(),
            importer
                .list_scenes_bytes_with(path.as_str(), &bytes, options)
                .unwrap_err(),
            importer
                .list_scenes_shared_bytes_with(path.as_str(), bytes.clone(), options)
                .unwrap_err(),
            importer
                .list_scenes_asset_with(&io, &path, options)
                .unwrap_err(),
            importer
                .list_dependencies_bytes_with(path.as_str(), &bytes, options)
                .unwrap_err(),
            importer
                .list_dependencies_shared_bytes_with(path.as_str(), bytes.clone(), options)
                .unwrap_err(),
            importer
                .list_dependencies_asset_with(&io, &path, options)
                .unwrap_err(),
        ]
    };
    let explicit = ImportOptions::new().with_format_id("named");
    let limits = [
        (ImportLimits::default().with_max_files(0), "files"),
        (ImportLimits::default().with_max_file_bytes(0), "file bytes"),
        (
            ImportLimits::default().with_max_total_bytes(0),
            "total bytes",
        ),
    ];
    for (limits, expected) in limits {
        for error in errors(&explicit.clone().with_limits(limits)) {
            assert!(
                matches!(error.kind(), ImportErrorKind::LimitExceeded { resource, .. } if *resource == expected)
            );
        }
    }

    let token = CancellationToken::new();
    token.cancel();
    for error in errors(&explicit.with_cancellation(token)) {
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    }
    for error in errors(&ImportOptions::new().with_format_id("NAMED")) {
        assert!(matches!(error.kind(), ImportErrorKind::UnknownFormatId(id) if id == "NAMED"));
        assert_eq!(
            error.to_string(),
            "no importer registered for format ID \"NAMED\""
        );
    }
    assert_eq!(bytes_read.load(Ordering::Relaxed), 0);
    assert!(!importer.cancellation().is_cancelled());
    assert!(importer.list_scenes_asset(&io, &path).is_ok());
}

#[test]
fn cancellation_from_discovery_progress_stops_the_operation() {
    let path = "model.toy";
    let token = CancellationToken::new();
    let discovery = importer(Named)
        .with_cancellation(token.clone())
        .with_progress(move |event| {
            if event.stage == "complete" {
                token.cancel();
            }
        });
    let error = discovery.list_scenes_bytes(path, b"asset").unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    let token = CancellationToken::new();
    let options = ImportOptions::new()
        .with_cancellation(token.clone())
        .with_progress(move |event| {
            if event.stage == "complete" {
                token.cancel();
            }
        });
    let error = importer(DependencyCatalog)
        .list_dependencies_bytes_with(path, b"paint.bin", &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[derive(Clone, Copy)]
struct ReadCase(fn(&mut ImportContext<'_>) -> Result<(), ImportError>);

impl FormatImporter for ReadCase {
    fn info(&self) -> FormatInfo {
        Named.info()
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        self.0(ctx)?;
        Ok(Scene::default())
    }
}

#[test]
fn relative_errors_distinguish_missing_backends_from_explicit_policy_denials() {
    struct DenyingIo;
    impl AssetIo for DenyingIo {
        fn open(&self, _: &AssetPath) -> Result<AssetHandle, IoError> {
            Ok(AssetHandle::Bytes(SharedBytes::from(&b"primary"[..])))
        }

        fn resolve(&self, _: &AssetPath, _: &str) -> Result<AssetPath, IoError> {
            Err(IoError::ExternalDenied)
        }
    }

    let import = importer(ReadCase(|ctx| {
        let origin = ctx.source_path().clone();
        ctx.read_relative(&origin, "sidecar.bin").map(|_| ())
    }));
    let path = AssetPath::new("nested/model.toy").unwrap();
    let no_backend = import.read_bytes(path.as_str(), b"primary").unwrap_err();
    let denied = import.read_asset(&DenyingIo, &path).unwrap_err();
    assert!(matches!(no_backend.io_error(), Some(IoError::NoBackend)));
    assert!(matches!(denied.io_error(), Some(IoError::ExternalDenied)));
    assert!(denied.to_string().contains("sidecar.bin"));
    assert!(matches!(
        denied.kind(),
        ImportErrorKind::Reference { origin, reference, .. }
            if *origin == path && reference == "sidecar.bin"
    ));
}

struct StreamCase {
    data: Cursor<&'static [u8]>,
    reported_length: u64,
    interrupted: bool,
    cancel: Option<CancellationToken>,
}

impl StreamCase {
    fn new(bytes: &'static [u8], reported_length: u64) -> Self {
        Self {
            data: Cursor::new(bytes),
            reported_length,
            interrupted: false,
            cancel: None,
        }
    }
}

impl Read for StreamCase {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if !std::mem::replace(&mut self.interrupted, true) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
        let limit = bytes.len().min(2);
        self.data.read(&mut bytes[..limit])
    }
}

impl Seek for StreamCase {
    fn seek(&mut self, offset: SeekFrom) -> io::Result<u64> {
        match offset {
            SeekFrom::End(0) => Ok(self.reported_length),
            _ => self.data.seek(offset),
        }
    }
}

impl AssetStream for StreamCase {}

struct Streams<F>(F);

impl<F: Fn(&str) -> Result<AssetHandle, IoError> + Send + Sync> AssetIo for Streams<F> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.0(path.as_str())
    }
}

#[test]
fn rejected_admissions_do_not_count_against_the_file_limit() {
    let io = Streams(|name: &str| {
        let bytes: &[u8] = if name == "large.bin" { b"big" } else { b"x" };
        Ok(AssetHandle::Bytes(bytes.into()))
    });
    let import = ReadCase(|ctx| {
        let origin = ctx.source_path().clone();
        let error = ctx.read_relative(&origin, "large.bin").unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { .. }
        ));
        assert_eq!(ctx.read_relative(&origin, "small.bin")?.1.as_ref(), b"x");
        Ok(())
    });
    let path = AssetPath::new("model.toy").unwrap();
    for (max_file_bytes, max_total_bytes) in [(2, 8), (8, 2)] {
        let limits = ImportLimits::default()
            .with_max_file_bytes(max_file_bytes)
            .with_max_total_bytes(max_total_bytes)
            .with_max_files(2);
        let report = importer(import)
            .with_limits(limits)
            .read_asset(&io, &path)
            .unwrap();
        assert_eq!(report.loaded_assets().count(), 2);
    }
}

#[test]
fn backend_limit_failures_do_not_cache_or_consume_the_file_budget() {
    let refused = AtomicUsize::new(0);
    let io = Streams(|name: &str| {
        if name == "large.bin" {
            refused.fetch_add(1, Ordering::Relaxed);
            return Err(IoError::LimitExceeded {
                resource: "backend bytes",
                maximum: 2,
                actual: 3,
            });
        }
        Ok(AssetHandle::Bytes(SharedBytes::from(&b"x"[..])))
    });
    let import = ReadCase(|ctx| {
        let origin = ctx.source_path().clone();
        for _ in 0..2 {
            let error = ctx.read_relative(&origin, "large.bin").unwrap_err();
            assert!(matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "backend bytes",
                    maximum: 2,
                    actual: 3,
                }
            ));
        }
        assert_eq!(ctx.read_relative(&origin, "small.bin")?.1.as_ref(), b"x");
        Ok(())
    });
    let report = importer(import)
        .with_limits(ImportLimits::default().with_max_files(2))
        .read_asset(&io, &AssetPath::new("model.toy").unwrap())
        .unwrap();
    assert_eq!(refused.load(Ordering::Relaxed), 2);
    assert_eq!(report.loaded_assets().count(), 2);
}

#[test]
fn bounded_reads_retry_interruptions_cap_growth_and_refund_truncated_sidecars() {
    let io = Streams(|name: &str| {
        let (bytes, reported_length): (&[u8], u64) = match name {
            "truncated.bin" => (b"short", 8),
            "growing.bin" => (b"prefix++ignored", 8),
            _ => return Ok(AssetHandle::Bytes(SharedBytes::from(&b"x"[..]))),
        };
        Ok(AssetHandle::Stream(Box::new(StreamCase::new(
            bytes,
            reported_length,
        ))))
    });
    let import = ReadCase(|ctx| {
        let origin = ctx.source_path().clone();
        let error = ctx.read_relative(&origin, "truncated.bin").unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::Asset { source: IoError::Io(source), .. }
                if source.kind() == io::ErrorKind::UnexpectedEof
        ));
        let (_, bytes) = ctx.read_relative(&origin, "growing.bin")?;
        assert_eq!(bytes.as_ref(), b"prefix++");
        Ok(())
    });
    let report = importer(import)
        .with_limits(ImportLimits::default().with_max_total_bytes(9))
        .read_asset(&io, &AssetPath::new("model.toy").unwrap())
        .unwrap();
    assert_eq!(report.loaded_assets().count(), 2);
}

#[test]
fn primary_can_be_reopened_as_a_relative_reference_without_double_charging() {
    let opens = AtomicUsize::new(0);
    let io = Streams(|_: &str| {
        opens.fetch_add(1, Ordering::Relaxed);
        Ok(AssetHandle::Stream(Box::new(StreamCase::new(b"data", 4))))
    });
    let import = ReadCase(|ctx| {
        let origin = ctx.source_path().clone();
        assert!(matches!(ctx.open_primary()?, AssetHandle::Stream(_)));
        let (_, bytes) = ctx.read_relative(&origin, "model.toy")?;
        assert_eq!(bytes.as_ref(), b"data");
        assert!(SharedBytes::ptr_eq(&bytes, &ctx.read_primary()?));
        Ok(())
    });
    let path = AssetPath::new("folder/model.toy").unwrap();
    let report = importer(import)
        .with_limits(
            ImportLimits::default()
                .with_max_files(1)
                .with_max_total_bytes(4),
        )
        .read_asset(&io, &path)
        .unwrap();
    assert_eq!(opens.load(Ordering::Relaxed), 2);
    assert_eq!(report.loaded_assets().collect::<Vec<_>>(), [&path]);
}

#[test]
fn cancellation_during_a_bounded_sidecar_read_is_reported_as_cancelled() {
    let cancel = CancellationToken::new();
    let io = Streams(|name: &str| {
        if name == "sidecar.bin" {
            let mut stream = StreamCase::new(b"sidecar", 7);
            stream.cancel = Some(cancel.clone());
            return Ok(AssetHandle::Stream(Box::new(stream)));
        }
        Ok(AssetHandle::Bytes(SharedBytes::from(&b"primary"[..])))
    });
    let import = ReadCase(|ctx| {
        let origin = ctx.source_path().clone();
        ctx.read_relative(&origin, "sidecar.bin").map(|_| ())
    });
    let error = importer(import)
        .with_cancellation(cancel.clone())
        .read_asset(&io, &AssetPath::new("model.toy").unwrap())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[test]
fn scene_limits_count_distinct_images_and_only_explicit_indices() {
    let shared: SharedBytes = SharedBytes::from([13, 29]);
    let make_image = |bytes| {
        Image::new(ImageData::Encoded {
            bytes,
            media_type: None,
            uri: None,
        })
    };
    let mut scene = Scene {
        images: vec![make_image(shared.clone()), make_image(shared)],
        ..Default::default()
    };
    let limits = ImportLimits::default()
        .with_max_image_bytes(2)
        .with_max_indices(0);
    limits.validate_scene(&scene).unwrap();
    scene.images.push(make_image(SharedBytes::from([13, 29])));
    let error = limits.validate_scene(&scene).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "image bytes",
            actual: 4,
            maximum: 2
        }
    ));

    scene.images.pop();
    scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3]; 3].into(),
    )]));
    limits.validate_scene(&scene).unwrap();
    scene.meshes[0].primitives[0].indices = Some(vec![0, 1, 2]);
    assert!(matches!(
        limits.validate_scene(&scene).unwrap_err().kind(),
        ImportErrorKind::LimitExceeded {
            resource: "indices",
            actual: 3,
            maximum: 0
        }
    ));
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn filesystem_stream_keeps_io_errors_and_resolves_nested_sidecars() {
    let root = std::env::temp_dir().join(format!("baozi-fs-io-{}", std::process::id()));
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
    let native = bundle.join("model.toy");
    let extensionless = bundle.join("model");
    std::fs::write(&native, b"asset").unwrap();
    std::fs::write(&extensionless, b"asset").unwrap();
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
    assert_eq!(result.loaded_assets().count(), 3);
    let named = importer(Named);
    assert_eq!(
        named.list_scenes_file(&native).unwrap(),
        [SceneSummary::new(0, None, true)]
    );
    assert!(
        importer(ReadCase(|_| panic!("dependency discovery must not import")))
            .list_dependencies_file(&native)
            .unwrap()
            .is_empty()
    );
    let options = ImportOptions::new()
        .with_format_id("named")
        .with_option(Name("from file".into()));
    let report = named.read_file_with(&extensionless, &options).unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("from file"));
    assert_eq!(
        named
            .list_scenes_file_with(&extensionless, &options)
            .unwrap(),
        [SceneSummary::new(0, None, true)]
    );
    assert_eq!(
        importer(DependencyCatalog)
            .list_dependencies_file_with(
                &extensionless,
                &ImportOptions::new().with_format_id("dependency-catalog"),
            )
            .unwrap(),
        [AssetDependency::new(
            "asset",
            Some(AssetPath::new("asset").unwrap()),
            DependencyKind::Image,
            true,
        )]
    );
    let unknown = options.with_format_id("missing");
    for error in [
        named.read_file_with(&native, &unknown).unwrap_err(),
        named.list_scenes_file_with(&native, &unknown).unwrap_err(),
        named
            .list_dependencies_file_with(&native, &unknown)
            .unwrap_err(),
    ] {
        assert!(matches!(error.kind(), ImportErrorKind::UnknownFormatId(id) if id == "missing"));
    }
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
