use std::{
    collections::HashMap,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};

use baozi::{AssetObservation, ImageLoadPolicy, ImportLimits, ImportMode, Importer};
use baozi_bevy::{BaoziPlugin, BaoziSceneReport};
use bevy::{
    asset::{
        AssetPlugin,
        io::{
            AssetReader, AssetReaderError, AssetSourceBuilder, PathStream, Reader,
            ReaderNotSeekableError, SeekableReader,
            memory::{Dir, MemoryAssetReader},
        },
    },
    prelude::*,
    tasks::futures_lite::AsyncRead,
};

use super::{advance_until, app_with_source, assert_load_failure, headless_with_plugin, load};

const OBJ: &[u8] = b"mtllib a.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
struct ReadCount {
    opens: usize,
    bytes: usize,
}

#[derive(Clone, Default)]
struct ReadCounts(Arc<Mutex<HashMap<PathBuf, ReadCount>>>);

impl ReadCounts {
    fn get(&self, path: &str) -> ReadCount {
        self.0
            .lock()
            .unwrap()
            .get(Path::new(path))
            .copied()
            .unwrap_or_default()
    }
}

struct RecordingReader<R> {
    inner: R,
    counts: ReadCounts,
    path: PathBuf,
}

impl<R: Reader> AsyncRead for RecordingReader<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(bytes)) = result {
            this.counts
                .0
                .lock()
                .unwrap()
                .get_mut(&this.path)
                .unwrap()
                .bytes += bytes;
        }
        result
    }
}

impl<R: Reader> Reader for RecordingReader<R> {
    fn seekable(&mut self) -> Result<&mut dyn SeekableReader, ReaderNotSeekableError> {
        Err(ReaderNotSeekableError)
    }
}

#[derive(Clone)]
struct RecordingAssetReader {
    inner: MemoryAssetReader,
    counts: ReadCounts,
}

impl AssetReader for RecordingAssetReader {
    async fn read<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
        self.counts
            .0
            .lock()
            .unwrap()
            .entry(path.to_owned())
            .or_default()
            .opens += 1;
        if path == Path::new("unreadable.png") {
            return Err(io::Error::from(ErrorKind::PermissionDenied).into());
        }
        let inner = self.inner.read(path).await?;
        Ok(RecordingReader {
            inner,
            counts: self.counts.clone(),
            path: path.to_owned(),
        })
    }

    async fn read_meta<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
        self.inner.read_meta(path).await
    }

    async fn read_directory<'a>(
        &'a self,
        path: &'a Path,
    ) -> Result<Box<PathStream>, AssetReaderError> {
        self.inner.read_directory(path).await
    }

    async fn is_directory<'a>(&'a self, path: &'a Path) -> Result<bool, AssetReaderError> {
        self.inner.is_directory(path).await
    }
}

fn recording_source(files: &[(&str, &[u8])]) -> (AssetSourceBuilder, Dir, ReadCounts) {
    let dir = Dir::default();
    for (path, bytes) in files {
        dir.insert_asset(Path::new(path), bytes.to_vec());
    }
    let counts = ReadCounts::default();
    let reader = RecordingAssetReader {
        inner: MemoryAssetReader { root: dir.clone() },
        counts: counts.clone(),
    };
    (
        AssetSourceBuilder::new(move || Box::new(reader.clone())),
        dir,
        counts,
    )
}

fn recording_app(source: AssetSourceBuilder, plugin: BaoziPlugin) -> App {
    let mut app = app_with_source(source, AssetPlugin::default());
    app.add_plugins(plugin);
    app.finish();
    app.cleanup();
    app
}

#[test]
fn sidecar_reads_at_most_the_smaller_byte_budget_plus_one() {
    let mtl = vec![b' '; 4096];
    for (file, total, expected, reason) in [
        (80, 1024, 81, "model dependency bytes"),
        (1024, OBJ.len() as u64 + 30, 31, "model source bytes"),
    ] {
        let (source, _, counts) = recording_source(&[("triangle.obj", OBJ), ("a.mtl", &mtl)]);
        let limits = ImportLimits::default()
            .with_max_file_bytes(file)
            .with_max_total_bytes(total);
        let mut app = recording_app(source, BaoziPlugin::new().with_limits(limits));
        assert_load_failure(&mut app, "test://triangle.obj", reason);
        assert_eq!(
            counts.get("a.mtl"),
            ReadCount {
                opens: 1,
                bytes: expected
            }
        );
    }
}

#[test]
fn sidecar_changes_reload_the_model() {
    use bevy::asset::io::{AssetSourceEvent, AssetWatcher};

    struct Watcher;
    impl AssetWatcher for Watcher {}
    type SendEvent = Box<dyn Fn(AssetSourceEvent) + Send + Sync>;

    let (source, dir, counts) =
        recording_source(&[("triangle.obj", OBJ), ("a.mtl", b"newmtl A\n")]);
    let send_event = Arc::new(Mutex::new(None::<SendEvent>));
    let source = source.with_watcher({
        let send_event = send_event.clone();
        move |sender| {
            *send_event.lock().unwrap() = Some(Box::new(move |event| {
                sender.try_send(event).unwrap();
            }));
            Some(Box::new(Watcher))
        }
    });
    let asset_plugin = AssetPlugin {
        watch_for_changes_override: Some(true),
        ..default()
    };
    let mut app = app_with_source(source, asset_plugin);
    app.add_plugins(BaoziPlugin::new());
    app.finish();
    app.cleanup();
    let _model = load::<WorldAsset>(&mut app, "test://triangle.obj");
    assert_eq!(counts.get("a.mtl").opens, 1);
    dir.insert_asset_text(Path::new("a.mtl"), "newmtl B\n");
    send_event.lock().unwrap().as_ref().unwrap()(AssetSourceEvent::ModifiedAsset("a.mtl".into()));
    advance_until(&mut app, |_| counts.get("a.mtl").opens == 2);
}

#[test]
fn processed_asset_server_reads_sidecars_from_the_processed_source() {
    use bevy::asset::AssetMode;

    let (_, dir, counts) = recording_source(&[("triangle.obj", OBJ), ("a.mtl", b"newmtl A\n")]);
    dir.insert_meta_text(
        Path::new("a.mtl"),
        r#"(meta_format_version: "1.0", asset: Ignore)"#,
    );
    let reader = RecordingAssetReader {
        inner: MemoryAssetReader { root: dir },
        counts: counts.clone(),
    };
    let source = AssetSourceBuilder::new(|| Box::new(MemoryAssetReader::default()))
        .with_processed_reader(move || Box::new(reader.clone()));
    let mut app = app_with_source(
        source,
        AssetPlugin {
            mode: AssetMode::Processed,
            use_asset_processor_override: Some(false),
            ..default()
        },
    );
    app.add_plugins(BaoziPlugin::new());
    app.finish();
    app.cleanup();
    let report = load::<BaoziSceneReport>(&mut app, "test://triangle.obj#Report");
    let reports = app.world().resource::<Assets<BaoziSceneReport>>();
    let report = reports.get(&report).unwrap();
    assert!(report.observed_assets.iter().any(|asset| {
        asset.path.as_str() == "a.mtl" && asset.status == AssetObservation::loaded(9)
    }));
    assert_eq!(counts.get("a.mtl"), ReadCount { opens: 1, bytes: 9 });
}

#[test]
fn image_policies_skip_image_reads_and_keep_shared_required_buffers() {
    let gltf = br#"{
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "buffers":[{"uri":"shared.bin","byteLength":36}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
        "images":[{"uri":"present.png"},{"uri":"missing.png"},{"uri":"unreadable.png"},{"uri":"shared.bin"}]
    }"#;
    let buffer: Vec<_> = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    for policy in [ImageLoadPolicy::Skip, ImageLoadPolicy::ExternalRefOnly] {
        let (source, _, counts) = recording_source(&[
            ("model.gltf", gltf),
            ("shared.bin", &buffer),
            ("present.png", super::PAINT),
        ]);
        let importer = Arc::new(Importer::default().with_image_load_policy(policy));
        let mut app = recording_app(
            source,
            BaoziPlugin::new()
                .with_importer(importer)
                .with_limits(ImportLimits::default().with_max_files(2)),
        );
        let _: Handle<WorldAsset> = load(&mut app, "test://model.gltf");
        assert_eq!(
            counts.get("shared.bin"),
            ReadCount {
                opens: 1,
                bytes: 36
            }
        );
        for path in ["present.png", "missing.png", "unreadable.png"] {
            assert_eq!(counts.get(path), ReadCount::default(), "{path}");
        }
    }
}

#[test]
fn missing_sidecars_use_observation_budget_instead_of_file_slots() {
    let obj = b"mtllib a.mtl\nmtllib b.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let limits = ImportLimits::default().with_max_files(2);
    let plugin = BaoziPlugin::new()
        .with_limits(limits)
        .with_importer(Arc::new(Importer::default().with_mode(ImportMode::Lenient)));
    let mut missing = headless_with_plugin(&[("triangle.obj", obj)], plugin.clone());
    let report = load::<BaoziSceneReport>(&mut missing, "test://triangle.obj#Report");
    let reports = missing.world().resource::<Assets<BaoziSceneReport>>();
    let report = reports.get(&report).unwrap();
    for path in ["a.mtl", "b.mtl"] {
        assert!(report.observed_assets.iter().any(|observation| {
            observation.path.as_str() == path && observation.status == AssetObservation::Missing
        }));
    }

    let mut found = headless_with_plugin(
        &[
            ("triangle.obj", obj),
            ("a.mtl", b"newmtl A\n"),
            ("b.mtl", b"newmtl B\n"),
        ],
        plugin,
    );
    assert_load_failure(&mut found, "test://triangle.obj", "model sources");
}

#[test]
fn observation_budget_caps_attempts_before_opening_sidecars() {
    let path = format!("{}.png", "a".repeat(512));
    let gltf = format!(r#"{{"asset":{{"version":"2.0"}},"images":[{{"uri":"{path}"}}]}}"#);
    let (source, _, counts) = recording_source(&[("model.gltf", gltf.as_bytes())]);
    let limits = ImportLimits::default().with_max_asset_observation_bytes(256);
    let mut app = recording_app(source, BaoziPlugin::new().with_limits(limits));
    assert_load_failure(&mut app, "test://model.gltf", "asset observation bytes");
    assert_eq!(counts.get(&path), ReadCount::default());
}
