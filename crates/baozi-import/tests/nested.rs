use std::io::{self, Cursor};
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_core::{NodeId, Scene};
use baozi_import::io::ObservingAssetIo;
use baozi_import::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, CancellationToken, Diagnostic,
    FormatImporter, FormatInfo, ImportContext, ImportError, ImportErrorKind, ImportLimits,
    ImportMode, ImportOption, ImportOptions, Importer, IoError, MatchConfidence, MemoryAssetIo,
    ObservedAsset, PathError, ProbeInput, Severity,
};

const BUNDLE: FormatInfo = FormatInfo::new("bundle", "Bundle", &["bundle"]);
const PART: FormatInfo = FormatInfo::new("part", "Part", &["part"]);

struct Plugin<F>(FormatInfo, F);

impl<F> FormatImporter for Plugin<F>
where
    F: Fn(&mut ImportContext<'_>) -> Result<Scene, ImportError> + Send + Sync + 'static,
{
    fn info(&self) -> FormatInfo {
        self.0
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        self.1(ctx)
    }
}

fn bundle(
    import: impl Fn(&mut ImportContext<'_>) -> Result<Scene, ImportError> + Send + Sync + 'static,
) -> Importer {
    Importer::default().with_format(Plugin(BUNDLE, import))
}

fn path(name: &str) -> AssetPath {
    AssetPath::new(name).unwrap()
}

fn memory(assets: &[(&str, &[u8])]) -> MemoryAssetIo {
    let mut io = MemoryAssetIo::new();
    for &(name, bytes) in assets {
        io.insert(path(name), bytes);
    }
    io
}

fn loaded(name: &str, byte_len: u64) -> ObservedAsset {
    ObservedAsset::new(path(name), AssetObservation::loaded(byte_len))
}

struct OpenAssets<F>(F);

impl<F: Fn(&AssetPath) -> Result<AssetHandle, IoError> + Send + Sync> AssetIo for OpenAssets<F> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.0(path)
    }
}

const STREAMED_MESH: &[u8] = &[b'M'; 4097];

struct StreamedAssets;

impl AssetIo for StreamedAssets {
    fn open(&self, asset: &AssetPath) -> Result<AssetHandle, IoError> {
        match asset.as_str() {
            "robot/model" => Ok(AssetHandle::Bytes(b"robot".as_slice().into())),
            "robot/parts/mesh.DAT" => Ok(AssetHandle::Stream(Box::new(Cursor::new(STREAMED_MESH)))),
            "robot/parts/paint.bin" => Ok(AssetHandle::Bytes(b"paint".as_slice().into())),
            _ => Err(io::Error::from(io::ErrorKind::NotFound).into()),
        }
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        let reference = match reference {
            "mesh-alias" => "parts/mesh.DAT",
            "paint.bin" => reference,
            _ => return Err(IoError::ExternalDenied),
        };
        Ok(origin.resolve_from_file(reference)?)
    }
}

struct MeshName(&'static str);

impl ImportOption for MeshName {}

struct StreamedMesh;

impl FormatImporter for StreamedMesh {
    fn info(&self) -> FormatInfo {
        PART
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        if probe.header == &STREAMED_MESH[..4096]
            && probe.total_len == Some(4097)
            && probe.extension_hint == Some("dat")
        {
            MatchConfidence::High
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        assert_eq!(ctx.source_path().as_str(), "robot/parts/mesh.DAT");
        assert_eq!(ctx.primary_len(), 4097);
        assert!(ctx.primary_shared_bytes().is_none());
        assert_eq!(ctx.read_primary()?.as_ref(), STREAMED_MESH);
        let origin = ctx.source_path().clone();
        assert_eq!(
            ctx.read_relative(&origin, "paint.bin")?.1.as_ref(),
            b"paint"
        );
        assert_eq!(ctx.mode(), ImportMode::Strict);
        let mut scene = Scene::new();
        scene.name = Some(ctx.option::<MeshName>().unwrap().0.to_owned());
        Ok(scene)
    }
}

#[test]
fn nested_relative_probes_and_rewinds_the_child_with_inherited_options() {
    let report = bundle(|ctx| ctx.import_nested_relative("mesh-alias"))
        .with_format(StreamedMesh)
        .with_format_id(BUNDLE.id)
        .with_fallback_option(MeshName("decoded mesh"))
        .with_mode(ImportMode::Strict)
        .with_limits(
            ImportLimits::default()
                .with_max_files(3)
                .with_max_total_bytes(4107),
        )
        .read_asset(&StreamedAssets, &path("robot/model"))
        .unwrap();
    assert_eq!(report.format, BUNDLE);
    assert_eq!(report.nested_format_ids, [PART.id]);
    assert_eq!(report.scene.name.as_deref(), Some("decoded mesh"));
    assert_eq!(
        report.observed_assets,
        [
            loaded("robot/model", 5),
            loaded("robot/parts/mesh.DAT", 4097),
            loaded("robot/parts/paint.bin", 5),
        ]
    );
}

#[test]
fn default_resolved_admission_enforces_the_resolver_and_requires_an_exact_match() {
    struct SameOrigin {
        assets: MemoryAssetIo,
        child_checks: AtomicUsize,
    }

    impl AssetIo for SameOrigin {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            self.assets.open(path)
        }

        fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
            let reference = match reference {
                "https://assets.example/alias.part" => "child.part",
                "https://assets.example/child.part"
                    if self.child_checks.fetch_add(1, Ordering::Relaxed) != 0 =>
                {
                    return Err(IoError::ExternalDenied);
                }
                reference => reference,
            };
            Ok(origin.resolve_uri_same_origin(reference)?)
        }
    }

    let root = "https://assets.example/root.bundle";
    let child = "https://assets.example/child.part";
    let alias = "https://assets.example/alias.part";
    let external = "https://external.example/child.part";
    let io = ObservingAssetIo::new(
        SameOrigin {
            assets: memory(&[(root, b"r"), (child, b"c"), (alias, b"a"), (external, b"e")]),
            child_checks: AtomicUsize::new(0),
        },
        {
            let child_opens = AtomicUsize::new(0);
            move |asset, _| {
                if asset.as_str() == child {
                    assert_eq!(child_opens.fetch_add(1, Ordering::Relaxed), 0);
                } else {
                    assert_eq!(asset.as_str(), root);
                }
            }
        },
    );
    let error = bundle(move |ctx| {
        let error = ctx.import_nested(&path(external)).unwrap_err();
        assert!(matches!(
            error.io_error(),
            Some(IoError::Path(PathError::CrossOrigin))
        ));
        let error = ctx.import_nested(&path(alias)).unwrap_err();
        assert!(matches!(error.io_error(), Some(IoError::ExternalDenied)));
        ctx.import_nested(&path(child))?;
        ctx.import_nested(&path(child))
    })
    .with_format(Plugin(PART, |_: &mut ImportContext<'_>| Ok(Scene::new())))
    .read_asset(&io, &path(root))
    .unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::ExternalDenied)));
    assert_eq!(error.asset_path(), Some(&path(child)));
    assert_eq!(error.observed_assets(), [loaded(root, 1), loaded(child, 1)]);
}

#[test]
fn memory_nested_import_accepts_resolved_paths_in_its_namespace() {
    for (root, child) in [
        ("models/root.bundle", "parts/child.part"),
        (
            "https://assets.example/root.bundle",
            "https://external.example/child.part",
        ),
    ] {
        let io = memory(&[(root, b"r"), (child, b"c")]);
        let report = bundle(move |ctx| ctx.import_nested(&path(child)))
            .with_format(Plugin(PART, |_: &mut ImportContext<'_>| Ok(Scene::new())))
            .read_asset(&io, &path(root))
            .unwrap();
        assert_eq!(report.observed_assets, [loaded(root, 1), loaded(child, 1)]);
    }
}

fn reference_bundle(ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
    let bytes = ctx.read_primary()?;
    if bytes.is_empty() {
        Ok(Scene::new())
    } else {
        ctx.import_nested_relative(std::str::from_utf8(&bytes).unwrap())
    }
}

#[test]
fn nested_format_ids_include_descendants_and_recovered_decoders_once() {
    let io = memory(&[
        ("root.bundle", b"root"),
        ("child.bundle", b"leaf.part"),
        ("leaf.part", b"leaf"),
        ("broken.bad", b"broken"),
    ]);
    let report = bundle(|ctx| {
        if ctx.source_path().as_str() == "root.bundle" {
            ctx.import_nested_relative("child.bundle")?;
            ctx.import_nested_relative("leaf.part")?;
            ctx.import_nested_relative("broken.bad").unwrap_err();
            Ok(Scene::new())
        } else {
            reference_bundle(ctx)
        }
    })
    .with_format(Plugin(PART, |_: &mut ImportContext<'_>| Ok(Scene::new())))
    .with_format(Plugin(
        FormatInfo::new("broken", "Broken", &["bad"]),
        |_: &mut ImportContext<'_>| Err(ImportError::invalid_data("broken nested asset")),
    ))
    .read_asset(&io, &path("root.bundle"))
    .unwrap();
    assert_eq!(report.nested_format_ids, ["broken", BUNDLE.id, PART.id]);
}

#[test]
fn nested_import_rejects_an_active_ancestor_path() {
    let io = memory(&[
        ("root.bundle", b"parts/child.bundle"),
        ("parts/child.bundle", b".././root.bundle"),
    ]);
    let error = bundle(reference_bundle)
        .read_asset(&io, &path("root.bundle"))
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::InvalidData { message, .. } if message == "cyclic nested asset reference"
    ));
    assert_eq!(
        error.observed_assets(),
        [
            loaded("root.bundle", 18),
            ObservedAsset::new(path("parts/child.bundle"), AssetObservation::Failed),
        ]
    );
}

#[test]
fn nested_depth_respects_both_the_configured_limit_and_the_hard_cap() {
    for (configured, allowed) in [(0, 0), (2, 2), (100, 32)] {
        let mut io = MemoryAssetIo::new();
        for depth in 0..allowed {
            io.insert(
                path(&format!("{depth}.bundle")),
                format!("{}.bundle", depth + 1).into_bytes(),
            );
        }
        let last = path(&format!("{allowed}.bundle"));
        io.insert(last.clone(), b"".as_slice());
        let importer = bundle(reference_bundle)
            .with_limits(ImportLimits::default().with_max_depth(configured));
        let root = path("0.bundle");
        assert_eq!(
            importer
                .read_asset(&io, &root)
                .unwrap()
                .loaded_assets()
                .count(),
            allowed + 1
        );

        io.insert(last, b"extra.bundle".as_slice());
        let error = importer.read_asset(&io, &root).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource: "nested import depth", maximum, actual }
                if *maximum == allowed as u64 && *actual == (allowed + 1) as u64
        ));
        assert_eq!(error.observed_assets().len(), allowed + 1);
    }
}

#[test]
fn nested_byte_budget_includes_the_root_sources_and_decoded_allocations() {
    let io = memory(&[
        ("root.bundle", b"r"),
        ("first.part", b"ab"),
        ("second.part", b"cd"),
    ]);
    let importer = bundle(|ctx| {
        ctx.reserve_bytes("bundle decoded bytes", 1)?.commit();
        ctx.import_nested(&path("first.part"))?;
        ctx.import_nested(&path("second.part"))?;
        assert_eq!(ctx.budget().used(), 9);
        Ok(Scene::new())
    })
    .with_format(Plugin(PART, |ctx: &mut ImportContext<'_>| {
        if ctx.source_path().as_str() == "first.part" {
            ctx.reserve_bytes("part decoded bytes", 3)?.commit();
        }
        Ok(Scene::new())
    }));
    let root = path("root.bundle");
    for (limit, requested, label) in [(6, 7, "part decoded bytes"), (8, 9, "total bytes")] {
        let error = importer
            .read_asset_with(
                &io,
                &root,
                &ImportOptions::new()
                    .with_limits(ImportLimits::default().with_max_total_bytes(limit)),
            )
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource, maximum, actual }
                if *resource == label && *maximum == limit && *actual == requested
        ));
    }
    importer
        .with_limits(ImportLimits::default().with_max_total_bytes(9))
        .read_asset(&io, &root)
        .unwrap();
}

#[test]
fn nested_file_admission_uses_the_root_and_parent_sidecar_count() {
    let io = memory(&[
        ("root.bundle", b"r"),
        ("settings.bin", b"s"),
        ("child.part", b"c"),
        ("textures.bin", b"t"),
    ]);
    let error = bundle(|ctx| {
        let origin = ctx.source_path().clone();
        ctx.read_relative(&origin, "settings.bin")?;
        ctx.import_nested_relative("child.part")
    })
    .with_format(Plugin(PART, |ctx: &mut ImportContext<'_>| {
        let origin = ctx.source_path().clone();
        ctx.read_relative(&origin, "textures.bin")?;
        Ok(Scene::new())
    }))
    .with_limits(ImportLimits::default().with_max_files(3))
    .read_asset(&io, &path("root.bundle"))
    .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "files",
            maximum: 3,
            actual: 4
        }
    ));
    assert_eq!(error.asset_path(), Some(&path("textures.bin")));
}

#[test]
fn failed_child_validation_preserves_evidence_and_admissions() {
    let io = memory(&[
        ("root.bundle", b"r"),
        ("broken.part", b"xx"),
        ("child.bin", b"s"),
        ("next.part", b"n"),
    ]);
    let report = bundle(|ctx| {
        ctx.warn(Diagnostic::warning("bundle.before", "before the child"));
        let error = ctx.import_nested_relative("broken.part").unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Validation(_)));
        assert_eq!(error.asset_path(), Some(&path("broken.part")));
        assert_eq!(ctx.budget().used(), 4);
        ctx.import_nested_relative("next.part")?;
        let error = ctx.import_nested_relative("next.part").unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "files",
                maximum: 4,
                actual: 5
            }
        ));
        ctx.warn(Diagnostic::warning("bundle.after", "after the children"));
        Ok(Scene::new())
    })
    .with_format(Plugin(PART, |ctx: &mut ImportContext<'_>| {
        let origin = ctx.source_path().clone();
        let mut scene = Scene::new();
        if origin.as_str() == "broken.part" {
            ctx.read_relative(&origin, "child.bin")?;
            assert!(
                ctx.read_relative(&origin, "missing.bin")
                    .unwrap_err()
                    .is_not_found()
            );
            ctx.warn(Diagnostic::warning("part.broken", "broken child"));
            scene.roots.push(NodeId::new(0));
        } else {
            ctx.warn(Diagnostic::warning("part.next", "next child"));
            ctx.warn(Diagnostic::error("part.omitted", "not retained"));
        }
        Ok(scene)
    }))
    .with_limits(
        ImportLimits::default()
            .with_max_files(4)
            .with_max_diagnostics(3),
    )
    .read_asset(&io, &path("root.bundle"))
    .unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|item| item.code)
            .collect::<Vec<_>>(),
        ["bundle.before", "part.broken", "part.next"]
    );
    assert!(report.diagnostics_truncated());
    assert_eq!(
        report.max_dropped_diagnostic_severity(),
        Some(Severity::Error)
    );
    assert_eq!(
        report.observed_assets,
        [
            loaded("root.bundle", 1),
            ObservedAsset::new(path("broken.part"), AssetObservation::Failed),
            loaded("child.bin", 1),
            ObservedAsset::new(path("missing.bin"), AssetObservation::Missing),
            loaded("next.part", 1),
        ]
    );
}

#[test]
fn failed_repeat_import_keeps_the_previously_loaded_dependency() {
    for (propagate, missing) in [(false, false), (true, false), (true, true)] {
        let io = changing_part((!missing).then_some(b"replacement".as_slice()));
        let result = bundle(move |ctx| {
            if ctx.source_path().as_str() == "root.bundle" {
                return ctx.import_nested_relative("container.bundle");
            }
            let scene = ctx.import_nested_relative("child.part")?;
            let error = ctx.import_nested_relative("child.part").unwrap_err();
            assert_eq!(error.asset_path(), Some(&path("child.part")));
            if missing {
                assert!(error.is_not_found());
            } else {
                assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
            }
            if propagate { Err(error) } else { Ok(scene) }
        })
        .with_format(Plugin(PART, |ctx: &mut ImportContext<'_>| {
            if ctx.read_primary()?.as_ref() == b"c" {
                Ok(Scene::new())
            } else {
                Err(ImportError::invalid_data("part could no longer be decoded"))
            }
        }))
        .read_asset(&io, &path("root.bundle"));
        let mut expected = [
            loaded("root.bundle", 1),
            loaded("container.bundle", 1),
            loaded("child.part", 1),
        ];
        if propagate {
            expected[1].status = AssetObservation::Failed;
            let error = result.unwrap_err();
            assert_eq!(error.asset_path(), Some(&path("child.part")));
            assert_eq!(error.observed_assets(), expected);
        } else {
            assert_eq!(result.unwrap().observed_assets, expected);
        }
    }
}

#[test]
fn a_propagated_repeat_error_preserves_each_previously_loaded_nested_path() {
    let io = changing_part(Some(b"replacement"));
    let error = bundle(|ctx| {
        if ctx.source_path().as_str() == "container.bundle" {
            return ctx.import_nested_relative("child.part");
        }
        ctx.import_nested_relative("container.bundle")?;
        ctx.import_nested_relative("container.bundle")
    })
    .with_format(Plugin(PART, |ctx: &mut ImportContext<'_>| {
        if ctx.read_primary()?.as_ref() != b"c" {
            return Err(ImportError::invalid_data("part could no longer be decoded"));
        }
        Ok(Scene::new())
    }))
    .read_asset(&io, &path("root.bundle"))
    .unwrap_err();
    assert_eq!(error.asset_path(), Some(&path("child.part")));
    assert_eq!(
        error.observed_assets(),
        [
            loaded("root.bundle", 1),
            loaded("container.bundle", 1),
            loaded("child.part", 1)
        ]
    );
}

fn changing_part(replacement: Option<&'static [u8]>) -> impl AssetIo {
    let attempts = AtomicUsize::new(0);
    OpenAssets(move |asset: &AssetPath| {
        let bytes: Option<&[u8]> = match asset.as_str() {
            "root.bundle" | "container.bundle" => Some(b"b"),
            "child.part" if attempts.fetch_add(1, Ordering::Relaxed) == 0 => Some(b"c"),
            "child.part" => replacement,
            _ => None,
        };
        let bytes = bytes.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        Ok(AssetHandle::Bytes(bytes.into()))
    })
}

#[test]
fn a_cancelled_repeat_import_keeps_the_original_loaded_length() {
    let io = changing_part(Some(b"replacement"));
    let error = bundle(|ctx| {
        ctx.import_nested_relative("child.part")?;
        ctx.import_nested_relative("child.part")
    })
    .with_format(Plugin(PART, |ctx: &mut ImportContext<'_>| {
        if ctx.read_primary()?.as_ref() == b"replacement" {
            ctx.cancellation().cancel();
        }
        Ok(Scene::new())
    }))
    .read_asset(&io, &path("root.bundle"))
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(
        error.observed_assets(),
        [loaded("root.bundle", 1), loaded("child.part", 1)]
    );
}

#[test]
fn cancelled_opens_preserve_observations_without_adding_failed_rows() {
    let assets = memory(&[("root.bundle", b"r"), ("child.part", b"c")]);
    let attempts = AtomicUsize::new(0);
    let io = OpenAssets(|asset: &AssetPath| match asset.as_str() {
        "missing.part" if attempts.fetch_add(1, Ordering::Relaxed) == 0 => assets.open(asset),
        "missing.part" | "cancelled.part" => Err(IoError::Cancelled),
        _ => assets.open(asset),
    });
    let report = bundle(|ctx| {
        assert!(
            ctx.import_nested_relative("missing.part")
                .unwrap_err()
                .is_not_found()
        );
        for name in ["missing.part", "cancelled.part"] {
            let error = ctx.import_nested_relative(name).unwrap_err();
            assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        }
        ctx.import_nested_relative("child.part")
    })
    .with_format(Plugin(PART, |_: &mut ImportContext<'_>| Ok(Scene::new())))
    .read_asset(&io, &path("root.bundle"))
    .unwrap();
    assert_eq!(
        report.observed_assets,
        [
            loaded("root.bundle", 1),
            ObservedAsset::new(path("missing.part"), AssetObservation::Missing),
            loaded("child.part", 1),
        ]
    );
}

#[test]
fn missing_and_rejected_children_leave_room_for_a_later_child() {
    let io = memory(&[
        ("root.bundle", b"r"),
        ("large.part", b"xx"),
        ("small.part", b"s"),
    ]);
    let importer = bundle(|ctx| {
        assert!(
            ctx.import_nested_relative("missing.part")
                .unwrap_err()
                .is_not_found()
        );
        let error = ctx.import_nested_relative("large.part").unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { .. }
        ));
        let scene = ctx.import_nested_relative("small.part")?;
        assert_eq!(ctx.budget().used(), 2);
        Ok(scene)
    })
    .with_format(Plugin(PART, |_: &mut ImportContext<'_>| Ok(Scene::new())));
    for (max_file_bytes, max_total_bytes) in [(1, 3), (3, 2)] {
        let limits = ImportLimits::default()
            .with_max_files(2)
            .with_max_file_bytes(max_file_bytes)
            .with_max_total_bytes(max_total_bytes);
        let report = importer
            .read_asset_with(
                &io,
                &path("root.bundle"),
                &ImportOptions::new().with_limits(limits),
            )
            .unwrap();
        assert_eq!(
            report.observed_assets,
            [
                loaded("root.bundle", 1),
                ObservedAsset::new(path("missing.part"), AssetObservation::Missing),
                ObservedAsset::new(path("large.part"), AssetObservation::Failed),
                loaded("small.part", 1),
            ]
        );
    }
}

#[test]
fn unregistered_nested_format_is_reported_at_the_child_path() {
    let io = memory(&[("root.bundle", b"r"), ("child.unknown", b"child")]);
    let error = bundle(|ctx| ctx.import_nested_relative("child.unknown"))
        .read_asset(&io, &path("root.bundle"))
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::UnknownFormat(asset) if asset == &path("child.unknown")
    ));
    assert_eq!(error.format(), Some(BUNDLE));
    assert_eq!(error.asset_path(), Some(&path("child.unknown")));
    assert_eq!(
        error.observed_assets(),
        [
            loaded("root.bundle", 1),
            ObservedAsset::new(path("child.unknown"), AssetObservation::Failed),
        ]
    );
}

#[test]
fn nested_import_requires_an_asset_backend() {
    let error = bundle(|ctx| ctx.import_nested_relative("child.part"))
        .read_bytes("root.bundle", b"r")
        .unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::NoBackend)));
    assert_eq!(error.asset_path(), Some(&path("child.part")));
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn filesystem_resolved_paths_use_the_backend_root_and_reference_policy() {
    use baozi_import::{ExternalRefPolicy, FsAssetIo};

    let io = FsAssetIo::new(env!("CARGO_MANIFEST_DIR"));
    let root = path("src/lib.rs");
    let importer = bundle(|ctx| ctx.import_nested(&path("README.md")))
        .with_format_id(BUNDLE.id)
        .with_format(Plugin(
            FormatInfo::new("notes", "Notes", &["md"]),
            |_: &mut ImportContext<'_>| Ok(Scene::new()),
        ));
    let report = importer.read_asset(&io, &root).unwrap();
    assert_eq!(report.loaded_assets().nth(1), Some(&path("README.md")));

    let error = importer
        .read_asset(&io.with_policy(ExternalRefPolicy::Deny), &root)
        .unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::ExternalDenied)));
}

#[test]
fn child_completion_leaves_outer_progress_open_until_parent_validation() {
    use std::sync::{Arc, Mutex};

    let events = Arc::new(Mutex::new(Vec::new()));
    let io = memory(&[("root.bundle", b"r"), ("child.part", b"c")]);
    let recorded = events.clone();
    let error = bundle(|ctx| {
        let mut scene = ctx.import_nested_relative("child.part")?;
        scene.roots.push(NodeId::new(0));
        Ok(scene)
    })
    .with_format(Plugin(PART, |_: &mut ImportContext<'_>| Ok(Scene::new())))
    .with_progress(move |event| recorded.lock().unwrap().push(event.stage.to_owned()))
    .read_asset(&io, &path("root.bundle"))
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Validation(_)));
    let stages = events.lock().unwrap();
    assert_eq!(stages.last().map(String::as_str), Some("nested_complete"));
    assert!(stages.iter().all(|stage| stage != "complete"));
}

#[test]
fn a_valid_child_must_fit_scene_limits_before_the_parent_can_use_it() {
    let io = memory(&[("root.bundle", b"r"), ("child.part", b"c")]);
    bundle(|ctx| {
        let error = ctx.import_nested_relative("child.part").unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "nodes",
                maximum: 1,
                actual: 2
            }
        ));
        assert_eq!(error.asset_path(), Some(&path("child.part")));
        Ok(Scene::new())
    })
    .with_format(Plugin(PART, |_: &mut ImportContext<'_>| {
        let mut scene = Scene::new();
        scene.add_root_node(baozi_core::Node::new());
        scene.add_root_node(baozi_core::Node::new());
        Ok(scene)
    }))
    .with_limits(ImportLimits::default().with_max_nodes(1))
    .read_asset(&io, &path("root.bundle"))
    .unwrap();
}

#[test]
fn child_cancellation_is_observed_before_returning_to_the_parent() {
    let cancellation = CancellationToken::new();
    let child_reads = AtomicUsize::new(0);
    let cancel_on_read = cancellation.clone();
    let io = ObservingAssetIo::new(
        OpenAssets(|asset: &AssetPath| match asset.as_str() {
            "root.bundle" => Ok(AssetHandle::Bytes(b"r".as_slice().into())),
            "child.part" => Ok(AssetHandle::Stream(Box::new(Cursor::new(b"c")))),
            _ => Err(io::Error::from(io::ErrorKind::NotFound).into()),
        }),
        move |asset, _| {
            if asset.as_str() == "child.part" && child_reads.fetch_add(1, Ordering::Relaxed) == 1 {
                cancel_on_read.cancel();
            }
        },
    );
    let error = bundle(|ctx| {
        let error = ctx.import_nested_relative("child.part").unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        let error = ctx
            .import_nested_relative("../../outside.part")
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        Ok(Scene::new())
    })
    .with_format(Plugin(PART, |ctx: &mut ImportContext<'_>| {
        ctx.warn(Diagnostic::warning("part.started", "before cancellation"));
        let error = ctx.read_primary().unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        Err(ImportError::invalid_data("the parser stopped"))
    }))
    .with_cancellation(cancellation)
    .read_asset(&io, &path("root.bundle"))
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(error.diagnostics()[0].code, "part.started");
    assert_eq!(
        error.observed_assets(),
        [loaded("root.bundle", 1), loaded("child.part", 1)]
    );
}
