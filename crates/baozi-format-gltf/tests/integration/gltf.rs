use baozi_core::*;
use baozi_format_gltf::{
    GltfImporter, GltfOptions, GltfSceneSelection, GltfSkinWeightSumPolicy, GltfStrictPreset,
    GltfStrictTolerances,
};
use baozi_import::{
    FormatRegistry, ImportError, ImportErrorKind, ImportLimits, ImportMode, ImportOptions,
    ImportReport, Importer,
};
use serde_json::{Value, json};

fn importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats)
}

fn exact_importer() -> Importer {
    importer()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::exact_strict())
}

fn read(importer: &Importer, document: &Value) -> Result<ImportReport, ImportError> {
    importer.read_bytes("model.gltf", &serde_json::to_vec(document).unwrap())
}

#[test]
fn strict_presets_resolve_in_order_of_precedence() {
    let document = json!({
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[0]}], "nodes":[{"rotation":[0,0,0,0.994]}]
    });
    let strict = || importer().with_mode(ImportMode::Strict);
    assert_eq!(
        GltfStrictTolerances::default(),
        GltfStrictTolerances::khronos_validator()
    );
    assert_eq!(GltfOptions::default().strict_tolerances, None);
    let default_report = read(&strict(), &document).unwrap();
    assert_eq!(default_report.diagnostics[0].code, "gltf-node-rotation");
    for configured in [
        strict().with_option(GltfOptions::default()),
        strict().with_option(GltfOptions::khronos_validator()),
        strict().with_option(GltfStrictPreset::KhronosValidator),
        strict()
            .with_option(GltfOptions::khronos_validator())
            .with_option(GltfStrictPreset::Exact),
    ] {
        assert_eq!(read(&configured, &document).unwrap(), default_report);
    }
    for configured in [
        exact_importer(),
        strict().with_option(GltfStrictPreset::Exact),
        strict()
            .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(0)))
            .with_option(GltfStrictPreset::Exact),
        exact_importer().with_option(GltfStrictPreset::KhronosValidator),
    ] {
        let error = read(&configured, &document).unwrap_err();
        assert!(
            error.to_string().contains("finite unit quaternion"),
            "{error}"
        );
    }
}

#[test]
fn strict_preset_builders_compose_with_scene_selection() {
    let document = json!({
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[0]}, {"name":"selected", "nodes":[1]}],
        "nodes":[{}, {"rotation":[0,0,0,0.994]}]
    });
    let options = ImportOptions::new()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(1)));
    let selected = importer().with_options(options.clone());
    assert_eq!(
        read(&selected, &document).unwrap().scene.name.as_deref(),
        Some("selected")
    );
    for configured in [
        selected.with_gltf_strict_preset(GltfStrictPreset::Exact),
        importer().with_options(options.with_gltf_strict_preset(GltfStrictPreset::Exact)),
    ] {
        let error = read(&configured, &document).unwrap_err();
        assert!(
            error.to_string().contains("finite unit quaternion"),
            "{error}"
        );
    }
}

#[test]
fn lenient_defaults_to_first_scene_and_preserves_optional_extensions() {
    let document = json!({
        "asset": {"version":"2.0"},
        "scenes":[{"name":"first", "nodes":[0]}, {"name":"second", "nodes":[1]}],
        "nodes":[{"name":"blue", "extensions":{"KHR_lights_punctual":{"light":0}}, "extras":{"nested":[true, 3]}}, {"name":"unused"}],
        "extensionsUsed":["KHR_lights_punctual","VENDOR_note"],
        "extensions":{"KHR_lights_punctual":{"lights":[{"type":"point", "color":[0,0,1], "intensity":2.0}]}, "VENDOR_note":{"labels":["a","b"]}}
    });
    let report = read(&importer(), &document).unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("first"));
    assert_eq!(report.scene.nodes.len(), 1);
    assert_eq!(report.scene.lights[0].color, [0.0, 0.0, 1.0]);
    assert_eq!(report.scene.lights[0].intensity, 2.0);
    assert_eq!(
        report.scene.metadata.get("VENDOR_note"),
        Some(&MetadataValue::String(r#"{"labels":["a","b"]}"#.into()))
    );
    assert!(report.scene.nodes[0].metadata.contains_key("extras"));
    assert!(report.diagnostics.len() >= 2);
    let mut explicit_scene = document.clone();
    explicit_scene["scene"] = json!(0);
    let strict = importer().with_mode(ImportMode::Strict);
    let error = read(&strict, &explicit_scene).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unrecognized glTF extension VENDOR_note")
    );
    let report = read(
        &importer()
            .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(1))),
        &document,
    )
    .unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("second"));
}

#[test]
fn malformed_glb_and_declared_required_extensions_are_rejected() {
    assert!(
        importer()
            .read_bytes("bad.glb", b"glTF\x02\0\0\0\x20\0\0\0")
            .is_err()
    );
    assert!(
        read(
            &importer(),
            &json!({"asset":{"version":"2.0"}, "extensionsRequired":["VENDOR_missing"]})
        )
        .is_err()
    );
}

#[test]
fn accessor_count_limits_precede_implicit_zero_allocation() {
    let mut document = point_document();
    document["accessors"][0]["count"] = json!(1_000_000);
    let limits = ImportLimits::default().with_max_vertices(3);
    let error = read(&importer().with_limits(limits), &document).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "vertices",
            actual: 1_000_000,
            maximum: 3,
        }
    ));
}

fn point_document() -> Value {
    json!({"asset":{"version":"2.0"}, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}, "mode":0}]}],
        "accessors":[{"count":1, "type":"VEC3", "componentType":5126, "min":[0,0,0], "max":[0,0,0]}]
    })
}

#[test]
fn invalid_strict_tolerances_fail_even_without_matching_asset_data() {
    type Builder = fn(GltfStrictTolerances, f64) -> GltfStrictTolerances;
    let fields: [(&str, Builder); 9] = [
        (
            "normal_length",
            GltfStrictTolerances::with_normal_length_tolerance,
        ),
        (
            "tangent_length",
            GltfStrictTolerances::with_tangent_length_tolerance,
        ),
        (
            "node_rotation_length",
            GltfStrictTolerances::with_node_rotation_length_tolerance,
        ),
        (
            "animation_rotation_length",
            GltfStrictTolerances::with_animation_rotation_length_tolerance,
        ),
        (
            "instance_rotation_length",
            GltfStrictTolerances::with_instance_rotation_length_tolerance,
        ),
        ("skin_weight_sum", |tolerances, value| {
            tolerances.with_skin_weight_sum_policy(GltfSkinWeightSumPolicy::Fixed(value))
        }),
        (
            "f32_extrema_relative",
            GltfStrictTolerances::with_f32_extrema_relative_tolerance,
        ),
        (
            "f32_color_rounding",
            GltfStrictTolerances::with_f32_color_rounding_tolerance,
        ),
        (
            "matrix_orthogonality",
            GltfStrictTolerances::with_matrix_orthogonality_tolerance,
        ),
    ];
    let document = json!({"asset": {"version": "2.0"}});
    for (field, builder) in fields {
        for invalid in [f64::NAN, f64::INFINITY, -1.0] {
            let tolerances = builder(GltfStrictTolerances::exact(), invalid);
            let options = GltfOptions::default().with_strict_tolerances(tolerances);
            let strict = importer()
                .with_mode(ImportMode::Strict)
                .with_option(options);
            let error = read(&strict, &document).unwrap_err();
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
            assert!(error.to_string().contains(field), "{error}");
        }
    }
}

#[test]
fn selected_scene_ignores_unused_resource_uris_and_shares_encoded_images() {
    let mut doc = point_document();
    doc["meshes"][0]["primitives"][0]["material"] = json!(1);
    doc["materials"] = json!([
        {"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}},
        {"pbrMetallicRoughness":{"baseColorTexture":{"index":1}}, "emissiveTexture":{"index":2}}
    ]);
    doc["textures"] = json!([{"source":0}, {"source":1}, {"source":2}]);
    doc["images"] = json!([{"uri":"unused.png"},{"uri":"data:image/png;base64,AAEC"},{"uri":"data:image/png;base64,AAEC"}]);
    let report = read(&importer(), &doc).unwrap();
    assert_eq!(report.scene.materials.len(), 1);
    assert_eq!(
        report.scene.meshes[0].primitives[0].material,
        Some(MaterialId(0))
    );
    assert_eq!(report.scene.images.len(), 2);
    let (ImageData::Encoded { bytes: a, .. }, ImageData::Encoded { bytes: b, .. }) =
        (&report.scene.images[0].data, &report.scene.images[1].data)
    else {
        panic!("missing encoded images")
    };
    assert!(a.ptr_eq(b));
    assert_eq!(&**a, &[0, 1, 2]);
    assert_eq!(report.loaded_assets().count(), 1);
    doc["textures"][0] = json!({"extensions":{"VENDOR_image":{"source":0}}});
    let report = read(&importer(), &doc).unwrap();
    assert_eq!(report.scene.textures.len(), 2);
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    let error = read(&importer(), &doc).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("texture 0 has no supported image source")
    );
}

#[test]
fn glb_and_interleaved_sparse_accessors_emit_all_primitive_modes() {
    let modes = [
        TopologyKind::Points,
        TopologyKind::Lines,
        TopologyKind::LineLoop,
        TopologyKind::LineStrip,
        TopologyKind::Triangles,
        TopologyKind::TriangleStrip,
        TopologyKind::TriangleFan,
    ];
    let mut doc = point_document();
    doc["buffers"] = json!([{"byteLength":112}]);
    doc["bufferViews"] = json!([
        {"buffer":0,"byteLength":96,"byteStride":16},
        {"buffer":0,"byteOffset":96,"byteLength":1},
        {"buffer":0,"byteOffset":100,"byteLength":12}
    ]);
    doc["accessors"][0] = json!({"bufferView":0,"count":6,"type":"VEC3","componentType":5126,
        "min":[0,0,0],"max":[5,42,0],"sparse":{"count":1,"indices":{"bufferView":1,"componentType":5121},"values":{"bufferView":2}}});
    doc["meshes"][0]["primitives"] = json!(
        (0..7)
            .map(|mode| json!({"attributes":{"POSITION":0}, "mode":mode}))
            .collect::<Vec<_>>()
    );
    let mut bin = vec![0; 112];
    for i in 0..6 {
        bin[i * 16..i * 16 + 4].copy_from_slice(&(i as f32).to_le_bytes());
    }
    bin[96] = 1;
    bin[100..104].copy_from_slice(&1.0f32.to_le_bytes());
    bin[104..108].copy_from_slice(&42.0f32.to_le_bytes());
    let glb = glb(&doc, &[(b"BIN\0", &bin)]);
    let report = importer().read_bytes("synthetic.glb", &glb).unwrap();
    let primitives = &report.scene.meshes[0].primitives;
    assert_eq!(primitives.len(), modes.len());
    for (p, mode) in primitives.iter().zip(modes) {
        assert_eq!(p.topology, mode);
        assert_eq!(p.positions.get_f32(1), [1.0, 42.0, 0.0]);
        assert_eq!(p.positions.get_f32(5), [5.0, 0.0, 0.0]);
    }
}

fn glb(document: &Value, chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut json = serde_json::to_vec(document).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut glb = b"glTF\x02\x00\x00\x00\x00\x00\x00\x00".to_vec();
    for (kind, bytes) in std::iter::once((b"JSON", json.as_slice())).chain(chunks.iter().copied()) {
        assert!(bytes.len().is_multiple_of(4));
        glb.extend(u32::try_from(bytes.len()).unwrap().to_le_bytes());
        glb.extend(kind);
        glb.extend(bytes);
    }
    let length = u32::try_from(glb.len()).unwrap();
    glb[8..12].copy_from_slice(&length.to_le_bytes());
    glb
}

#[test]
fn utf8_bom_and_null_optionals_follow_import_mode() {
    let mut doc = point_document();
    doc["scene"] = Value::Null;
    doc["nodes"][0]["rotation"] = Value::Null;
    assert!(read(&importer().with_mode(ImportMode::Strict), &doc).is_err());
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend(serde_json::to_vec(&doc).unwrap());
    let report = importer().read_bytes("bom.gltf", &bytes).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-bom")
    );
    assert!(
        importer()
            .with_mode(ImportMode::Strict)
            .read_bytes("bom.gltf", &bytes)
            .is_err()
    );
}

#[path = "../gltf/compatibility.rs"]
mod compatibility;

#[path = "../gltf/discovery.rs"]
mod discovery;

#[path = "../gltf/materials.rs"]
mod materials;

#[path = "../gltf/mesh.rs"]
mod mesh;

#[path = "../gltf/scene.rs"]
mod scene;
