use baozi_core::{MetadataMap, MetadataValue};
use baozi_format_gltf::GltfImporter;
use baozi_import::{DiagnosticSubject, FormatRegistry, ImportLimits, ImportMode, Importer};
use serde_json::{Value, json};

const XMP: &str = "KHR_xmp_json_ld";
const PNG_1X1: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC";

fn importer(mode: ImportMode) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(GltfImporter::default()).unwrap();
    Importer::new(registry).with_mode(mode)
}

fn read(
    mode: ImportMode,
    doc: &Value,
) -> Result<baozi_import::ImportReport, baozi_import::ImportError> {
    let bytes = serde_json::to_vec(doc).unwrap();
    importer(mode).read_bytes("xmp.gltf", &bytes)
}

fn full_xmp_document() -> Value {
    // 1 triangle (3 Vec3 positions) + 2 timestamps + 2 Vec3 translations = 68 bytes.
    let mut bin = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for t in [0.0f32, 1.0] {
        bin.extend_from_slice(&t.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let buffer_uri = format!(
        "data:application/octet-stream;base64,{}",
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bin)
    );
    json!({
        "asset": {
            "version": "2.0",
            "extensions": { (XMP): { "packet": 0 } }
        },
        "extensionsUsed": [XMP],
        "extensions": {
            (XMP): {
                "packets": [
                    {
                        "@context": {
                            "dc": "http://purl.org/dc/elements/1.1/",
                            "custom": "https://example.com/ns/"
                        },
                        "dc:title": { "@type": "rdf:Alt", "rdf:_1": "Baozi Asset" },
                        "custom:extensions": { "extensions": "not-a-gltf-extension" },
                        "custom:nullable": null
                    },
                    {
                        "@context": { "dc": "http://purl.org/dc/elements/1.1/" },
                        "dc:creator": ["Baozi Author"]
                    }
                ]
            }
        },
        "scene": 0,
        "scenes": [{
            "name": "Main",
            "nodes": [0],
            "extensions": { (XMP): { "packet": 1 } }
        }],
        "nodes": [{
            "name": "Root",
            "mesh": 0,
            "extensions": { (XMP): { "packet": 0 } }
        }],
        "meshes": [{
            "name": "Tri",
            "primitives": [{ "attributes": { "POSITION": 0 }, "material": 0 }],
            "extensions": { (XMP): { "packet": 1 } }
        }],
        "materials": [{
            "name": "Mat",
            "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } },
            "extensions": { (XMP): { "packet": 0 } }
        }],
        "textures": [{ "source": 0 }],
        "images": [{
            "name": "Tex",
            "uri": format!("data:image/png;base64,{PNG_1X1}"),
            "extensions": { (XMP): { "packet": 1 } }
        }],
        "animations": [{
            "name": "Move",
            "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }],
            "samplers": [{ "input": 1, "output": 2 }],
            "extensions": { (XMP): { "packet": 0 } }
        }],
        "buffers": [{ "byteLength": bin.len(), "uri": buffer_uri }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 44, "byteLength": 24 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
            { "bufferView": 1, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] },
            { "bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3" }
        ]
    })
}

fn map(value: &MetadataValue) -> &MetadataMap {
    match value {
        MetadataValue::Map(map) => map,
        other => panic!("expected metadata map, got {other:?}"),
    }
}

#[test]
fn xmp_resolves_packets_onto_all_seven_valid_hosts_in_strict_mode() {
    let doc = full_xmp_document();
    let report = read(ImportMode::Strict, &doc).unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let scene = &report.scene;

    let packet0 = map(&scene.metadata["asset.KHR_xmp_json_ld"]);
    assert!(packet0.contains_key("@context"));
    assert_eq!(packet0.get("custom:nullable"), Some(&MetadataValue::Null));
    assert!(packet0.contains_key("custom:extensions"));

    let packet1 = map(&map(&scene.metadata["gltf.scene"])[XMP]);
    assert!(packet1.contains_key("dc:creator"));

    assert_eq!(
        scene.nodes[0].metadata.get(XMP),
        scene.metadata.get("asset.KHR_xmp_json_ld")
    );
    assert_eq!(
        scene.meshes[0].metadata.get(XMP),
        map(&scene.metadata["gltf.scene"]).get(XMP)
    );
    assert_eq!(
        scene.materials[0].metadata.get(XMP),
        scene.metadata.get("asset.KHR_xmp_json_ld")
    );
    assert_eq!(
        scene.images[0].metadata.get(XMP),
        map(&scene.metadata["gltf.scene"]).get(XMP)
    );
    assert_eq!(
        scene.animations[0].metadata.get(XMP),
        scene.metadata.get("asset.KHR_xmp_json_ld")
    );
    assert!(
        !scene.metadata.contains_key(XMP),
        "root packet table should resolve onto hosts rather than staying raw on scene root"
    );
}

#[test]
fn xmp_rejects_invalid_hosts_and_malformed_payloads_in_strict_and_recovers_in_lenient() {
    let mut bad_host = full_xmp_document();
    bad_host["textures"][0]["extensions"] = json!({ (XMP): { "packet": 0 } });
    let error = read(ImportMode::Strict, &bad_host).unwrap_err();
    assert!(error.to_string().contains("invalid host"), "{error}");
    let report = read(ImportMode::Lenient, &bad_host).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-extension-host")
    );

    // Out-of-range packet on an UNSELECTED scene must still fail Strict mode.
    let mut bad_unselected = full_xmp_document();
    bad_unselected["scenes"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "name": "Unused",
            "extensions": { (XMP): { "packet": 99 } }
        }));
    let error = read(ImportMode::Strict, &bad_unselected).unwrap_err();
    assert!(error.to_string().contains("out of range"), "{error}");
    assert!(read(ImportMode::Lenient, &bad_unselected).is_ok());

    // Wrong shape: `packet` at root, `packets` on node, empty packets, missing @context.
    for mut doc in [
        {
            let mut d = full_xmp_document();
            d["extensions"][XMP] = json!({ "packet": 0 });
            d
        },
        {
            let mut d = full_xmp_document();
            d["nodes"][0]["extensions"][XMP] = json!({ "packets": [] });
            d
        },
        {
            let mut d = full_xmp_document();
            d["extensions"][XMP] = json!({ "packets": [] });
            d
        },
        {
            let mut d = full_xmp_document();
            d["extensions"][XMP]["packets"][0] = json!({ "dc:title": "Missing Context" });
            d
        },
        {
            let mut d = full_xmp_document();
            d["extensions"][XMP]["packets"][0] = json!({ "@context": { "dc": 123 } });
            d
        },
    ] {
        assert!(read(ImportMode::Strict, &doc).is_err(), "{doc}");
        let report = read(ImportMode::Lenient, &doc).unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diag| diag.code == "gltf-xmp"),
            "{:?}",
            report.diagnostics
        );
        doc["extensionsUsed"] = json!([]);
        assert!(read(ImportMode::Strict, &doc).is_err());
    }
}

#[test]
fn xmp_fanout_respects_max_total_bytes_budget() {
    let mut doc = full_xmp_document();
    let payload = "x".repeat(4096);
    doc["extensions"][XMP]["packets"][0]["dc:description"] = json!(payload);
    doc["nodes"] = Value::Array(
        (0..64)
            .map(|i| json!({ "name": format!("n{i}"), "extensions": { (XMP): { "packet": 0 } } }))
            .collect(),
    );
    doc["scenes"][0]["nodes"] = Value::Array((0..64).map(|i| json!(i)).collect());
    doc["animations"] = json!([]);
    let bytes = serde_json::to_vec(&doc).unwrap();
    let mut limits = ImportLimits::default();
    limits.max_total_bytes = bytes.len() as u64 + 16 * 1024;
    let mut imp = importer(ImportMode::Strict);
    imp = imp.with_limits(limits);
    let error = imp.read_bytes("xmp_fanout.gltf", &bytes).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            baozi_import::ImportErrorKind::LimitExceeded { .. }
        ),
        "{error}"
    );
}

#[test]
fn invalid_mesh_xmp_identifies_its_source_mesh_and_referring_node() {
    let mut doc = full_xmp_document();
    doc["meshes"][0]["extensions"][XMP]["packet"] = json!(99);
    assert!(read(ImportMode::Strict, &doc).is_err());
    let report = read(ImportMode::Lenient, &doc).unwrap();
    let warning = report
        .diagnostics
        .iter()
        .find(|diag| diag.code == "gltf-xmp")
        .unwrap();
    assert!(warning.message.contains("on mesh 0"));
    assert_eq!(warning.subject, Some(DiagnosticSubject::Node { node: 0 }));
}
