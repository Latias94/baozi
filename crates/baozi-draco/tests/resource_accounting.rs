#[allow(dead_code)]
mod fixtures;

use std::sync::Arc;

use baozi_draco::DracoMeshDecoder;
use baozi_format_gltf::{GltfImporter, GltfOptions};
use baozi_import::{FormatRegistry, ImportErrorKind, ImportLimits, ImportMode, Importer};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;

#[test]
fn draco_scratch_counts_against_the_import_byte_limit() {
    let compressed = fixtures::raw();
    let document = serde_json::to_vec(&json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_draco_mesh_compression"],
        "extensionsRequired": ["KHR_draco_mesh_compression"],
        "buffers": [{
            "byteLength": compressed.len(),
            "uri": format!("data:application/octet-stream;base64,{}", STANDARD.encode(&compressed))
        }],
        "bufferViews": [{"buffer": 0, "byteLength": compressed.len()}],
        "accessors": [
            {"componentType": 5126, "count": 9, "type": "VEC3", "min": [0, 0, 0], "max": [4, 1, 0]},
            {"componentType": 5121, "count": 15, "type": "SCALAR"}
        ],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0},
            "indices": 1,
            "extensions": {"KHR_draco_mesh_compression": {"bufferView": 0, "attributes": {"POSITION": 17}}}
        }]}],
        "nodes": [{"mesh": 0}],
        "scenes": [{"nodes": [0]}],
        "scene": 0
    }))
    .unwrap();
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter).unwrap();
    let importer = Importer::new(formats)
        .with_mode(ImportMode::Strict)
        .with_option(
            GltfOptions::default().with_draco_decoder(Arc::new(DracoMeshDecoder::default())),
        );
    let report = importer
        .read_bytes("triangle-grid.gltf", &document)
        .unwrap();
    assert_eq!(report.scene.meshes[0].primitives[0].positions.len(), 9);

    let error = importer
        .with_limits(ImportLimits {
            max_total_bytes: 4096,
            ..Default::default()
        })
        .read_bytes("triangle-grid.gltf", &document)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "Draco working bytes",
            maximum: 4096,
            ..
        }
    ));
}
