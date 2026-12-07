use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_core::Scene;
use baozi_export::{
    CancellationToken, ExportContext, ExportDiagnostic, ExportError, ExportErrorKind,
    ExportFormatInfo, ExportMode, ExportOption, ExportOptions, ExportRegistry, ExportedAssets,
    Exporter, FormatExporter, util::warn_flattened_scene,
};

struct Label(&'static str);
impl ExportOption for Label {}

struct Bundle {
    sidecar_ptr: Arc<AtomicUsize>,
}

struct Override {
    id: &'static str,
    extensions: &'static [&'static str],
}

impl FormatExporter for Override {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new(self.id, self.id, self.extensions)
    }

    fn export(
        &self,
        _scene: &Scene,
        _ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        writer.write_all(self.id.as_bytes())?;
        Ok(())
    }
}

#[test]
fn builder_transfers_extension_ownership_without_removing_the_previous_encoders() {
    let options = ExportOptions::new().with_format_id("bundle");
    let scene = Scene::default();
    let mut registry = ExportRegistry::new();
    registry
        .register(Override {
            id: "bundle",
            extensions: &["bin", "json"],
        })
        .unwrap();
    registry
        .register(Override {
            id: "text",
            extensions: &["txt"],
        })
        .unwrap();
    let mut exporter = Exporter::new(registry);
    let error = exporter.register(Override {
        id: "mine",
        extensions: &["JSON", "txt"],
    });
    assert!(matches!(
        error.unwrap_err().kind(),
        ExportErrorKind::DuplicateFormat("mine")
    ));
    let exporter = exporter.with_format(Override {
        id: "mine",
        extensions: &["JSON", "txt"],
    });
    for name in ["model.json", "model.TXT"] {
        let (bytes, report) = exporter.export_to_bytes(name, &scene).unwrap();
        assert_eq!(bytes, b"mine");
        assert_eq!(report.format.id, "mine");
    }
    let (bytes, report) = exporter.export_to_bytes("model.bin", &scene).unwrap();
    assert_eq!(bytes, b"bundle");
    assert_eq!(report.format.id, "bundle");
    let (bytes, report) = exporter
        .export_to_bytes_with("model.json", &scene, &options)
        .unwrap();
    assert_eq!(bytes, b"bundle");
    assert_eq!(report.format.id, "bundle");
    assert!(exporter.registry().get("text").is_some());

    let mut exporter = exporter
        .with_format(Override {
            id: "other",
            extensions: &["txt"],
        })
        .with_format(Override {
            id: "mine",
            extensions: &["json", "TXT"],
        });
    let (bytes, _) = exporter.export_to_bytes("model.txt", &scene).unwrap();
    assert_eq!(bytes, b"mine");
    assert!(exporter.registry_mut().unregister("mine").is_some());
    assert!(exporter.registry().get("other").is_some());
    let error = exporter.export_to_bytes("model.txt", &scene).unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::UnknownFormat(_)));
}

#[test]
fn invalid_extensions_cannot_become_routes() {
    let mut registry = ExportRegistry::new();
    let plugin = |extensions| Override {
        id: "custom",
        extensions,
    };
    for invalid in [&[""][..], &[".valid"][..], &["tar.gz"][..]] {
        let error = registry.register(plugin(invalid)).unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
        assert!(registry.get("custom").is_none());
    }
    let duplicates = registry.register(plugin(&["foo", "FOO"])).unwrap_err();
    assert_eq!(duplicates.code(), "export.duplicate_format");
    assert!(registry.get("custom").is_none());
    registry.register(plugin(&["valid"])).unwrap();
    let error = registry
        .replace(plugin(&[".other"]))
        .err()
        .expect("invalid extensions cannot replace an encoder");
    assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
    assert_eq!(
        registry.get("custom").unwrap().info().extensions,
        &["valid"]
    );

    let exporter = Exporter::new(registry).with_format(plugin(&["", ".other", "valid"]));
    let (bytes, _) = exporter
        .export_to_bytes("asset.valid", &Scene::default())
        .unwrap();
    assert_eq!(bytes, b"custom");
    let error = exporter
        .export_to_bytes("asset.", &Scene::default())
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::UnknownFormat(_)));
}

impl FormatExporter for Bundle {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("bundle", "Test bundle", &["bin"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        warn_flattened_scene(scene, ctx, |_, _, _| false)?;
        for code in [
            "bundle.first",
            "bundle.first",
            "bundle.second",
            "bundle.third",
        ] {
            ctx.warn_loss(code, "test loss")?;
        }
        if ctx.supports_sidecars() {
            let first = ctx.reserve_sidecar_name("output", "bin");
            let second = ctx.reserve_sidecar_name("OUTPUT", ".bin");
            let bytes = vec![1, 2, 3];
            self.sidecar_ptr
                .store(bytes.as_ptr() as usize, Ordering::Relaxed);
            ctx.stage_sidecar(&first, || bytes)?;
            ctx.stage_sidecar(&second, || vec![4])?;
        }
        let text = ctx.option::<Label>().map_or("default", |label| label.0);
        writer.write_all(text.as_bytes())?;
        Ok(())
    }
}

fn exporter() -> (Exporter, Arc<AtomicUsize>) {
    let ptr = Arc::new(AtomicUsize::new(0));
    let mut exporter = Exporter::new(ExportRegistry::new());
    exporter
        .register(Bundle {
            sidecar_ptr: Arc::clone(&ptr),
        })
        .unwrap();
    (exporter, ptr)
}

#[test]
fn resolves_plugin_by_id_and_moves_owned_assets_to_memory_and_maps() {
    let (exporter, original_ptr) = exporter();
    assert_eq!(exporter.format_id(), None);
    let ptr = Arc::new(AtomicUsize::new(0));
    let exporter = exporter
        .with_format(Bundle {
            sidecar_ptr: Arc::clone(&ptr),
        })
        .with_format_id("bundle");
    assert_eq!(exporter.format_id(), Some("bundle"));
    let scene = Scene::default();
    let (bundle, report) = exporter.export_to_memory("output.data", &scene).unwrap();
    assert_eq!(report.format.id, "bundle");
    assert_eq!(
        bundle,
        ExportedAssets::new(
            "output.data",
            b"default".to_vec(),
            vec![
                ("output.bin".into(), vec![1, 2, 3]),
                ("OUTPUT_2.bin".into(), vec![4]),
            ],
        )
    );
    assert_eq!(report.written_sidecars, ["output.bin", "OUTPUT_2.bin"]);
    assert_eq!(original_ptr.load(Ordering::Relaxed), 0);
    assert_eq!(
        bundle.sidecars[0].1.as_ptr() as usize,
        ptr.load(Ordering::Relaxed)
    );

    let mut ordered = BTreeMap::new();
    let report = exporter
        .export_to_sink("output.bin", &scene, &mut ordered)
        .unwrap();
    assert_eq!(report.written_sidecars, ["output_2.bin", "OUTPUT_3.bin"]);
    assert_eq!(
        ordered["output_2.bin"].as_ptr() as usize,
        ptr.load(Ordering::Relaxed)
    );
    assert_eq!(ordered["output.bin"], b"default");

    let mut unordered = HashMap::new();
    exporter
        .export_to_sink("output.bin", &scene, &mut unordered)
        .unwrap();
    assert_eq!(ordered.into_iter().collect::<HashMap<_, _>>(), unordered);
    assert_eq!(
        unordered["output_2.bin"].as_ptr() as usize,
        ptr.load(Ordering::Relaxed)
    );
}

#[test]
fn per_call_options_cap_unique_diagnostics_without_altering_defaults() {
    let (exporter, _) = exporter();
    let scene = Scene::default();
    let options = ExportOptions::new()
        .with_format_id("bundle")
        .with_max_diagnostics(2)
        .with_option(Label("per call"));
    let (assets, report) = exporter
        .export_to_memory_with("output.data", &scene, &options)
        .unwrap();
    assert_eq!(assets.primary, b"per call");
    let inferred = options.clone().without_format_id();
    let (assets, inferred_report) = exporter
        .export_to_memory_with("output.bin", &scene, &inferred)
        .unwrap();
    assert_eq!(assets.primary, b"per call");
    assert_eq!(inferred_report.diagnostics, report.diagnostics);
    assert_eq!(
        report.diagnostics,
        [
            ExportDiagnostic::new("bundle.first", "test loss"),
            ExportDiagnostic::new("bundle.second", "test loss"),
        ]
    );

    let mut written = Vec::new();
    exporter
        .export_to_writer_with("output.data", &scene, &mut written, &options)
        .unwrap();
    let (bytes, _) = exporter
        .export_to_bytes_with("output.data", &scene, &options)
        .unwrap();
    assert_eq!(bytes, b"per call");
    assert_eq!(written, bytes);

    let mut sink = BTreeMap::new();
    exporter
        .export_to_sink_with("output.data", &scene, &mut sink, &options)
        .unwrap();
    assert_eq!(sink["output.data"], b"per call");
    assert_eq!(sink["output.bin"], [1, 2, 3]);

    let error = exporter.export_to_bytes("output.data", &scene).unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::UnknownFormat(_)));
    let (bytes, report) = exporter.export_to_bytes("output.bin", &scene).unwrap();
    assert_eq!(bytes, b"default");
    assert_eq!(report.diagnostics.len(), 3);

    let options = options
        .with_mode(ExportMode::Strict)
        .with_max_diagnostics(0);
    let error = exporter
        .export_to_memory_with("output.bin", &scene, &options)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "bundle.first",
            ..
        }
    ));
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn native_file_export_uses_per_call_format_id_and_options() {
    let (exporter, _) = exporter();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("output.data");
    let options = ExportOptions::new()
        .with_format_id("bundle")
        .with_option(Label("per file"));
    let report = exporter
        .export_to_file_with(&path, &Scene::default(), &options)
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"per file");
    assert_eq!(
        std::fs::read(path.with_extension("bin")).unwrap(),
        [1, 2, 3]
    );
    assert_eq!(report.format.id, "bundle");
}

#[test]
fn registry_replaces_by_id_and_can_unregister_the_replacement() {
    let (mut exporter, ptr) = exporter();
    let registry = exporter.registry_mut();
    let original = registry
        .replace(Bundle { sidecar_ptr: ptr })
        .unwrap()
        .unwrap();
    assert_eq!(original.info().name, "Test bundle");
    assert_eq!(registry.get("bundle").unwrap().info().extensions, &["bin"]);
    assert!(registry.unregister("bundle").is_some());
    assert!(registry.get("bundle").is_none());
    let options = ExportOptions::new().with_format_id("bundle");
    let error = exporter
        .export_to_bytes_with("output.bin", &Scene::default(), &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::UnknownFormat(id) if id == "bundle"));
}

#[test]
fn checks_cancellation_before_encoding_and_before_publishing_to_sink() {
    let (exporter, ptr) = exporter();
    let token = CancellationToken::new();
    token.cancel();
    let error = exporter
        .export_to_memory_with(
            "output.bin",
            &Scene::default(),
            &ExportOptions::new().with_cancellation(token),
        )
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_eq!(ptr.load(Ordering::Relaxed), 0);

    let exporter = exporter.with_cancellation(CancellationToken::new());
    let cancel = exporter.cancellation().clone();
    let error = exporter
        .with_progress(move |event| match event.stage {
            "publish" => cancel.cancel(),
            "complete" => panic!("cancelled export reported completion"),
            _ => (),
        })
        .export_to_sink("output.bin", &Scene::default(), |_: &str, _: &[u8]| {
            panic!("cancelled export reached the sink")
        })
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_ne!(ptr.load(Ordering::Relaxed), 0);
}

#[test]
fn cancellation_inside_a_custom_validation_policy_reaches_core_validation() {
    use baozi_core::ValidationError;

    struct ValidatingFormat(CancellationToken);

    impl FormatExporter for ValidatingFormat {
        fn info(&self) -> ExportFormatInfo {
            ExportFormatInfo::new("validate", "Test Validator", &["validation"])
        }

        fn validate_scene(&self, scene: &Scene) -> Result<(), ValidationError> {
            self.0.cancel();
            let result = scene.validate_allowing_sparse_morph_conflicts();
            assert_eq!(result, Err(ValidationError::Cancelled));
            result
        }

        fn export(
            &self,
            _: &Scene,
            _: &mut ExportContext<'_>,
            _: &mut dyn Write,
        ) -> Result<(), ExportError> {
            panic!("validation cancellation reached encoding")
        }
    }

    let token = CancellationToken::new();
    let error = Exporter::default()
        .with_format(ValidatingFormat(token.clone()))
        .with_cancellation(token)
        .export_to_bytes("scene.validation", &Scene::new())
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    let error = ExportError::from(ValidationError::Cancelled);
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
}

#[test]
fn a_progress_callback_can_cancel_during_one_large_write() {
    struct Payload;

    impl FormatExporter for Payload {
        fn info(&self) -> ExportFormatInfo {
            ExportFormatInfo::new("payload", "Payload", &["payload"])
        }

        fn export(
            &self,
            _: &Scene,
            _: &mut ExportContext<'_>,
            writer: &mut dyn Write,
        ) -> Result<(), ExportError> {
            writer.write_all(&vec![0; 1024 * 1024])?;
            Ok(())
        }
    }

    let token = CancellationToken::new();
    let callback_token = token.clone();
    let encode_events = AtomicUsize::new(0);
    let exporter = Exporter::default()
        .with_format(Payload)
        .with_cancellation(token)
        .with_progress(move |event| {
            if event.stage == "encode" && encode_events.fetch_add(1, Ordering::Relaxed) == 1 {
                assert_eq!(event.fraction, None);
                callback_token.cancel();
            }
        });
    let mut bytes = Vec::new();
    let error = exporter
        .export_to_writer("asset.payload", &Scene::new(), &mut bytes)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_eq!(bytes.len(), 256 * 1024);
}

#[test]
fn cancellation_from_inside_a_sink_write_finishes_publication() {
    let (exporter, _) = exporter();
    let token = CancellationToken::new();
    let mut written = Vec::new();
    let report = exporter
        .with_cancellation(token.clone())
        .export_to_sink("output.bin", &Scene::default(), |name: &str, _: &[u8]| {
            written.push(name.to_owned());
            token.cancel();
            Ok(())
        })
        .unwrap();
    assert_eq!(&written[..2], report.written_sidecars);
    assert_eq!(written[2], "output.bin");
}

#[cfg(feature = "format-stl")]
#[test]
fn stl_checks_cancellation_between_its_header_and_facets() {
    use baozi_core::{LogicalMesh, Primitive, TopologyKind};

    struct CancelOnWrite<'a> {
        token: CancellationToken,
        output: &'a mut Vec<u8>,
    }

    impl Write for CancelOnWrite<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.token.cancel();
            self.output.write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut scene = Scene::default();
    scene.meshes.push(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )]));
    let token = CancellationToken::new();
    let mut output = Vec::new();
    let writer = CancelOnWrite {
        token: token.clone(),
        output: &mut output,
    };
    let error = Exporter::default()
        .with_cancellation(token)
        .export_to_writer("part.stl", &scene, writer)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_eq!(output.len(), 84);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn cancellation_at_file_publication_preserves_the_existing_primary() {
    let (exporter, _) = exporter();
    let token = CancellationToken::new();
    let cancel = token.clone();
    let options = ExportOptions::new()
        .with_cancellation(token)
        .with_progress(move |event| {
            if event.stage == "publish" {
                cancel.cancel();
            }
        });
    let folder = tempfile::tempdir().unwrap();
    let primary = folder.path().join("output.bin");
    std::fs::write(&primary, b"old output").unwrap();
    let error = exporter
        .export_to_file_with(&primary, &Scene::default(), &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_eq!(std::fs::read(&primary).unwrap(), b"old output");
    assert_eq!(folder.path().read_dir().unwrap().count(), 1);
}

#[test]
fn default_registry_has_only_enabled_plugins() {
    let exporter = Exporter::default();
    let expected: Vec<_> = [
        ("stl", cfg!(feature = "format-stl")),
        ("obj", cfg!(feature = "format-obj")),
        ("ply", cfg!(feature = "format-ply")),
        ("urdf", cfg!(feature = "format-urdf")),
        ("mjcf", cfg!(feature = "format-mjcf")),
    ]
    .into_iter()
    .filter_map(|(id, enabled)| enabled.then_some(id))
    .collect();
    let registered: Vec<_> = exporter
        .registry()
        .formats()
        .map(|format| format.id)
        .collect();
    assert_eq!(registered, expected);
}

#[cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]
#[test]
fn classic_mesh_exporters_report_visibility_loss() {
    use baozi_core::{LogicalMesh, Node, Primitive, SceneSpace, TopologyKind};

    let mut scene = Scene::new();
    scene.space = SceneSpace::UNKNOWN;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )]));
    let root = scene.add_root_node(Node::new());
    scene.add_mesh_instance(root, mesh).unwrap();
    let mut hidden = scene.clone();
    hidden[root].visible = false;

    let strict = Exporter::default().with_mode(ExportMode::Strict);
    let lenient = Exporter::default().with_mode(ExportMode::Lenient);
    for (name, enabled) in [
        ("part.obj", cfg!(feature = "format-obj")),
        ("part.ply", cfg!(feature = "format-ply")),
        ("part.stl", cfg!(feature = "format-stl")),
    ] {
        if !enabled {
            continue;
        }
        let (visible, report) = strict.export_to_bytes(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty(), "{name}");
        let error = strict.export_to_bytes(name, &hidden).unwrap_err();
        assert_eq!(error.code(), "export.visibility", "{name}");
        let (bytes, report) = lenient.export_to_bytes(name, &hidden).unwrap();
        assert_eq!(report.diagnostics.len(), 1, "{name}");
        assert_eq!(report.diagnostics[0].code, "export.visibility", "{name}");
        assert_eq!(bytes, visible, "{name}");
    }
}
