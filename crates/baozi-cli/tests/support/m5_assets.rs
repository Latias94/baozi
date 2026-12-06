use serde_json::{Value, json};

pub fn triangle() -> (Vec<u8>, Vec<u8>) {
    let buffer = [0.0_f32, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let model = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 0, 1]}],
        "bufferViews": [{"buffer": 0, "byteLength": buffer.len(), "target": 34962}],
        "buffers": [{"uri": "mesh.bin", "byteLength": buffer.len()}]
    });
    (serde_json::to_vec(&model).unwrap(), buffer)
}

pub fn external_recipe() -> Value {
    json!({
        "schema_version": 1,
        "defs": {"part": {"op": "external_part", "logical_ref": "mesh.gltf"}},
        "roots": [{"source": "part"}]
    })
}
