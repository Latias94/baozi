use baozi_core::*;
use baozi_format_gltf::{GltfImporter, GltfOptions, GltfSceneSelection};
use baozi_import::{FormatRegistry, ImportError, ImportLimits, ImportMode, ImportReport, Importer};
use serde_json::{Value, json};

fn importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter).unwrap();
    Importer::new(formats)
}

fn read(importer: &Importer, document: &Value) -> Result<ImportReport, ImportError> {
    importer.read_bytes("model.gltf", &serde_json::to_vec(document).unwrap())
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
    assert!(report.scene.metadata.contains_key("VENDOR_note"));
    assert!(report.scene.nodes[0].metadata.contains_key("extras"));
    assert!(report.diagnostics.len() >= 2);
    assert!(read(&importer().with_mode(ImportMode::Strict), &document).is_err());
    let report = read(
        &importer().with_option(GltfOptions {
            scene_selection: GltfSceneSelection::Index(1),
        }),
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
fn khronos_simple_skin_is_admitted_with_default_options() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/consumers/assets/fixtures/upstream/Models/SimpleSkin");
    let path = root.join("glTF/SimpleSkin.gltf");
    let bytes = std::fs::read(path).unwrap();
    let mut io = baozi_import::MemoryAssetIo::new();
    let source = baozi_import::AssetPath::new("SimpleSkin.gltf").unwrap();
    io.insert(source.clone(), bytes.into());
    for entry in std::fs::read_dir(root.join("glTF")).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name.ends_with(".bin") {
            io.insert(
                baozi_import::AssetPath::new(&name).unwrap(),
                std::fs::read(entry.path()).unwrap().into(),
            );
        }
    }
    let report = importer().read_asset(&io, &source).unwrap();
    assert_eq!(report.scene.skins.len(), 1);
    assert!(!report.scene.animations.is_empty());
    let primitive = &report.scene.meshes[0].primitives[0];
    assert!(primitive.influences.is_some());
    report.scene.validate().unwrap();
}

#[test]
fn accessor_count_limits_precede_implicit_zero_allocation() {
    let document = json!({"asset":{"version":"2.0"}, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"count":1000000, "type":"VEC3", "componentType":5126}]
    });
    let limits = ImportLimits {
        max_vertices: 3,
        ..Default::default()
    };
    assert!(read(&importer().with_limits(limits), &document).is_err());
}

fn point_document() -> Value {
    json!({"asset":{"version":"2.0"}, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}, "mode":0}]}],
        "accessors":[{"count":1, "type":"VEC3", "componentType":5126, "min":[0,0,0], "max":[0,0,0]}]
    })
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
    assert!(std::sync::Arc::ptr_eq(a, b));
    assert_eq!(&**a, &[0, 1, 2]);
    assert_eq!(report.loaded_assets.len(), 1);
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
    let mut json = serde_json::to_vec(&doc).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut glb = b"glTF\x02\x00\x00\x00".to_vec();
    glb.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(json);
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(bin);
    let report = importer().read_bytes("synthetic.glb", &glb).unwrap();
    for (p, mode) in report.scene.meshes[0].primitives.iter().zip(modes) {
        assert_eq!(p.topology, mode);
        assert_eq!(p.positions.get_f32(1), [1.0, 42.0, 0.0]);
        assert_eq!(p.positions.get_f32(5), [5.0, 0.0, 0.0]);
    }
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

#[path = "gltf/materials.rs"]
mod materials;

#[path = "gltf/scene.rs"]
mod scene;
