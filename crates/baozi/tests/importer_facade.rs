use baozi_core::SharedBytes;
use std::sync::{Arc, Mutex};

use baozi::import::{FormatImporter, FormatInfo, FormatRegistry, ImportContext, ImportErrorKind};
use baozi::{
    AssetDependency, AssetPath, DependencyKind, ImportError, ImportMode, ImportOptions, Importer,
    IoError, MemoryAssetIo, Scene,
};

struct Fixture(SharedBytes);

impl FormatImporter for Fixture {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("fixture", "Fixture", &["fixture"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        ctx.recover("fixture.recovery", "recoverable fixture", None)?;
        Ok(Scene::default())
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        assert!(SharedBytes::ptr_eq(
            &self.0,
            &ctx.primary_shared_bytes().unwrap()
        ));
        let origin = ctx.source_path().clone();
        let reference = "preview.png";
        assert!(matches!(
            ctx.open_relative(&origin, reference)
                .unwrap_err()
                .io_error(),
            Some(IoError::NoBackend)
        ));
        Ok(vec![AssetDependency::new(
            reference,
            Some(ctx.resolve_reference(&origin, reference)?),
            DependencyKind::Image,
            false,
        )])
    }
}

#[test]
#[cfg(feature = "draco")]
fn draco_feature_does_not_replace_a_caller_supplied_decoder() {
    use baozi::formats::gltf::{
        DracoDecodeRequest, DracoDecodedPrimitive, DracoDecoder, GltfImporter, GltfOptions,
    };

    struct CustomDecoder;

    impl DracoDecoder for CustomDecoder {
        fn decode(
            &self,
            request: DracoDecodeRequest<'_>,
        ) -> Result<DracoDecodedPrimitive, ImportError> {
            assert_eq!(request.compressed, b"mock");
            assert_eq!(request.vertex_count, 3);
            Err(ImportError::invalid_data("custom decoder was called"))
        }
    }

    let input = br#"{
        "asset":{"version":"2.0"},
        "extensionsUsed":["KHR_draco_mesh_compression"],
        "extensionsRequired":["KHR_draco_mesh_compression"],
        "scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],
        "buffers":[{"uri":"data:application/octet-stream;base64,bW9jaw==","byteLength":4}],
        "bufferViews":[{"buffer":0,"byteLength":4}],
        "accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"extensions":{
            "KHR_draco_mesh_compression":{"bufferView":0,"attributes":{"POSITION":0}}
        }}]}]
    }"#;
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let error = importer.read_bytes("model.gltf", input).unwrap_err();
    assert!(error.to_string().contains("Draco:"), "{error}");
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    let custom = Importer::new(formats);
    let strict = ImportOptions::new().with_mode(ImportMode::Strict);
    let error = custom
        .read_bytes_with("model.gltf", input, &strict)
        .unwrap_err();
    assert!(error.to_string().contains("Draco:"), "{error}");
    let mut optional: serde_json::Value = serde_json::from_slice(input).unwrap();
    optional
        .as_object_mut()
        .unwrap()
        .remove("extensionsRequired");
    let optional = serde_json::to_vec(&optional).unwrap();
    for importer in [&Importer::default(), &custom] {
        let error = importer.read_bytes("model.gltf", &optional).unwrap_err();
        assert!(error.to_string().contains("Draco:"), "{error}");
    }
    let options =
        ImportOptions::new().with_option(GltfOptions::default().with_draco_decoder(CustomDecoder));
    let error = importer
        .read_bytes_with("model.gltf", input, &options)
        .unwrap_err();
    assert!(
        error.to_string().contains("custom decoder was called"),
        "{error}"
    );
}

#[test]
fn explicit_format_imports_use_per_call_options() {
    let bytes = b"asset";
    let importer = Importer::new(FormatRegistry::new())
        .with_format(Fixture(bytes.as_slice().into()))
        .with_format_id("fixture")
        .with_mode(ImportMode::Strict);
    #[cfg(feature = "postprocess")]
    let importer = importer.with_postprocess(baozi::Pipeline::new());
    let stages = Arc::new(Mutex::new(Vec::new()));
    let options = ImportOptions::new()
        .with_format_id("fixture")
        .with_mode(ImportMode::Lenient)
        .with_progress({
            let stages = Arc::clone(&stages);
            move |event| stages.lock().unwrap().push(event.stage.to_owned())
        });
    let path = AssetPath::new("model.unknown").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), bytes.as_slice());

    assert_eq!(importer.format_id(), Some("fixture"));
    assert!(importer.read_bytes(path.as_str(), bytes).is_err());
    assert!(importer.read_asset(&io, &path).is_err());
    let from_bytes = importer
        .read_bytes_with(path.as_str(), bytes, &options)
        .unwrap();
    let from_io = importer.read_asset_with(&io, &path, &options).unwrap();
    assert_eq!(from_bytes, from_io);
    assert_eq!(from_bytes.format.id, "fixture");
    assert_eq!(from_bytes.loaded_assets().collect::<Vec<_>>(), [&path]);
    assert_eq!(from_bytes.diagnostics[0].code, "fixture.recovery");
    let stages = stages.lock().unwrap();
    assert_eq!(
        stages.iter().filter(|stage| *stage == "complete").count(),
        2
    );
    #[cfg(feature = "postprocess")]
    assert_eq!(
        stages
            .iter()
            .filter(|stage| *stage == "import_complete")
            .count(),
        2
    );
}

#[cfg(feature = "format-gltf")]
#[test]
fn strict_gltf_preset_composes_with_scene_selection() {
    use baozi::formats::gltf::{GltfOptions, GltfSceneSelection, GltfStrictPreset};

    let document = br#"{
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[0]}, {"name":"selected", "nodes":[1]}],
        "nodes":[{}, {"rotation":[0,0,0,0.994]}]
    }"#;
    let importer = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(1)));
    let report = importer.read_bytes("model.gltf", document).unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("selected"));

    let error = importer
        .with_gltf_strict_preset(GltfStrictPreset::Exact)
        .read_bytes("model.gltf", document)
        .unwrap_err();
    assert!(
        error.to_string().contains("finite unit quaternion"),
        "{error}"
    );
}

#[cfg(feature = "postprocess")]
#[test]
fn import_report_preserves_retained_and_dropped_postprocess_severities() {
    use baozi::postprocess::{PostProcessDiagnostic, PostProcessPass, Severity as PassSeverity};
    use baozi::{ImportLimits, PassContext, Pipeline, PostProcessError, Severity};

    struct ReportDiagnostics;

    impl PostProcessPass for ReportDiagnostics {
        fn name(&self) -> &'static str {
            "test.prepare"
        }

        fn run(&self, _: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
            for (code, severity) in [
                ("test.error", PassSeverity::Error),
                ("test.warning", PassSeverity::Warning),
                ("test.info", PassSeverity::Info),
            ] {
                ctx.record_diagnostic(
                    PostProcessDiagnostic::new(self.name(), code, code).with_severity(severity),
                );
            }
            Ok(())
        }
    }

    let bytes = b"asset";
    let expected = [
        ("fixture.recovery", Severity::Warning),
        ("test.error", Severity::Error),
        ("test.warning", Severity::Warning),
        ("test.info", Severity::Info),
    ];
    for (limit, dropped) in [
        (1, Some(Severity::Error)),
        (2, Some(Severity::Warning)),
        (3, Some(Severity::Info)),
        (4, None),
    ] {
        let report = Importer::new(FormatRegistry::new())
            .with_format(Fixture(bytes.as_slice().into()))
            .with_limits(ImportLimits::default().with_max_diagnostics(limit))
            .with_postprocess(Pipeline::new().with(ReportDiagnostics))
            .read_bytes("model.fixture", bytes)
            .unwrap();
        assert_eq!(
            report
                .diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.code, diagnostic.severity))
                .collect::<Vec<_>>(),
            expected[..limit]
        );
        assert_eq!(report.has_errors(), limit >= 2);
        assert_eq!(report.max_dropped_diagnostic_severity(), dropped);
    }
}

#[cfg(all(feature = "format-gltf", feature = "postprocess"))]
#[test]
fn report_maps_imported_material_ids_through_the_pipeline() {
    use baozi::{PostProcessFlags, formats::gltf::material_source_index, scene::MaterialId};

    let document = br#"{
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": 0}, "material": 1, "mode": 0},
            {"attributes": {"POSITION": 0}, "material": 2, "mode": 0}
        ]}],
        "accessors": [
            {"type": "VEC3", "componentType": 5126, "count": 1, "min": [0, 0, 0], "max": [0, 0, 0]}
        ],
        "materials": [{"name": "omitted"}, {}, {}]
    }"#;
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let original = importer.read_bytes("model.gltf", document).unwrap();
    assert!(original.postprocess_remap.is_none());
    assert_eq!(original.scene.materials.len(), 2);
    assert_eq!(
        material_source_index(&original.scene, MaterialId(0)),
        Some(1)
    );
    assert_eq!(
        material_source_index(&original.scene, MaterialId(1)),
        Some(2)
    );

    let report = importer
        .with_flags(PostProcessFlags::REMOVE_REDUNDANT_MATERIALS)
        .read_bytes("model.gltf", document)
        .unwrap();
    let remap = report.postprocess_remap.unwrap();
    assert_eq!(remap.material(MaterialId(0)), Some(Some(MaterialId(0))));
    assert_eq!(remap.material(MaterialId(1)), Some(Some(MaterialId(0))));
    assert_eq!(remap.material(MaterialId(2)), None);
    assert_eq!(report.scene.materials.len(), 1);
    assert_eq!(material_source_index(&report.scene, MaterialId(0)), None);
    assert!(
        report.scene.meshes[0]
            .primitives
            .iter()
            .all(|row| row.material == Some(MaterialId(0)))
    );
}

#[test]
fn shared_dependency_discovery_reuses_the_primary_allocation() {
    let bytes: SharedBytes = b"asset".as_slice().into();
    let name = "https://cdn.example.test/models/asset.unknown";
    let importer = Importer::new(FormatRegistry::new())
        .with_format(Fixture(bytes.clone()))
        .with_format_id("unregistered");
    let error = importer
        .list_dependencies_shared_bytes(name, bytes.clone())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::UnknownFormatId(id) if id == "unregistered"));
    let options = ImportOptions::new().with_format_id("fixture");
    let dependencies = importer
        .list_dependencies_shared_bytes_with(name, bytes, &options)
        .unwrap();
    assert_eq!(
        dependencies,
        [AssetDependency::new(
            "preview.png",
            Some(AssetPath::new("https://cdn.example.test/models/preview.png").unwrap()),
            DependencyKind::Image,
            false,
        )]
    );
    let scenes = importer
        .list_scenes_bytes_with(name, b"asset", &options)
        .unwrap();
    assert_eq!(scenes.len(), 1);
    assert!(scenes[0].is_default);
    assert_eq!(importer.format_id(), Some("unregistered"));
}

#[cfg(feature = "format-gltf")]
#[test]
fn uri_dependency_discovery_respects_the_selected_resolver() {
    let importer = Importer::default();
    let name = "https://cdn.example.test/models/asset.gltf";
    let origin = AssetPath::new(name).unwrap();
    let bytes = br#"{
        "asset":{"version":"2.0"},
        "images":[
            {"uri":"../textures/a%20b.png?v=1"},
            {"uri":"//external.example.test/host.png"},
            {"uri":"http://cdn.example.test/scheme.png"},
            {"uri":"//cdn.example.test:8443/port.png"},
            {"uri":"file:///fixtures/local.png"}
        ]
    }"#;
    let from_bytes = importer.list_dependencies_bytes(name, bytes).unwrap();
    let from_shared = importer
        .list_dependencies_shared_bytes(name, SharedBytes::from(bytes.as_slice()))
        .unwrap();
    assert_eq!(from_shared, from_bytes);
    assert_eq!(
        from_bytes
            .iter()
            .map(|dep| (
                dep.reference.as_str(),
                dep.resolved.as_ref().map(AssetPath::as_str)
            ))
            .collect::<Vec<_>>(),
        [
            (
                "../textures/a%20b.png?v=1",
                Some("https://cdn.example.test/textures/a%20b.png?v=1")
            ),
            ("//external.example.test/host.png", None),
            ("http://cdn.example.test/scheme.png", None),
            ("//cdn.example.test:8443/port.png", None),
            ("file:///fixtures/local.png", None),
        ]
    );

    let mut io = MemoryAssetIo::new();
    io.insert(origin.clone(), bytes.as_slice());
    let from_io = importer.list_dependencies_asset(&io, &origin).unwrap();
    assert_eq!(
        from_io
            .iter()
            .map(|dep| dep.resolved.as_ref().map(AssetPath::as_str))
            .collect::<Vec<_>>(),
        [
            Some("https://cdn.example.test/textures/a%20b.png?v=1"),
            Some("https://external.example.test/host.png"),
            Some("http://cdn.example.test/scheme.png"),
            Some("https://cdn.example.test:8443/port.png"),
            Some("file:///fixtures/local.png"),
        ]
    );
}
