use baozi_core::{AttributeDomain, TopologyKind};
use baozi_gltf_conformance_consumer::importer;
use baozi_import::ImportMode;
use gltf::mesh::util::ReadColors;

use super::{assert_normalized, glb};

#[test]
fn normalized_u8_matches_every_rational_at_zero_ulp() {
    let packed = (0..=u8::MAX).collect();
    check_normalization(5121, u16::from(u8::MAX), packed);
}

#[test]
fn normalized_u16_matches_every_rational_at_zero_ulp() {
    let packed = (0..=u16::MAX).flat_map(u16::to_le_bytes).collect();
    check_normalization(5123, u16::MAX, packed);
}

fn check_normalization(component: u16, maximum: u16, mut binary: Vec<u8>) {
    let count = (usize::from(maximum) + 1) / 4;
    let color_bytes = binary.len();
    let position_bytes = count * 12;
    let buffer_bytes = color_bytes + position_bytes;
    // Each point carries four consecutive integer codes and a zero position.
    binary.resize(buffer_bytes, 0);
    let document = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "scene": 0,
            "scenes": [{{"nodes": [0]}}],
            "nodes": [{{"mesh": 0}}],
            "meshes": [{{"primitives": [{{"mode": 0, "attributes": {{"POSITION": 1, "COLOR_0": 0}}}}]}}],
            "buffers": [{{"byteLength": {buffer_bytes}}}],
            "bufferViews": [
                {{"buffer": 0, "byteLength": {color_bytes}, "target": 34962}},
                {{"buffer": 0, "byteOffset": {color_bytes}, "byteLength": {position_bytes}, "target": 34962}}
            ],
            "accessors": [
                {{"bufferView": 0, "componentType": {component}, "normalized": true, "count": {count}, "type": "VEC4"}},
                {{"bufferView": 1, "componentType": 5126, "count": {count}, "type": "VEC3",
                    "min": [0, 0, 0], "max": [0, 0, 0]}}
            ]
        }}"#
    );
    let bytes = glb(&document, &binary);

    let reference = gltf::Gltf::from_slice(&bytes).unwrap();
    let source_mesh = reference.meshes().next().unwrap();
    let source_primitive = source_mesh.primitives().next().unwrap();
    let reader = source_primitive.reader(|buffer| {
        assert_eq!(buffer.index(), 0);
        reference.blob.as_deref()
    });
    // gltf-rs's convenience conversion multiplies by a rounded reciprocal.
    let raw: Vec<_> = match reader.read_colors(0).unwrap() {
        ReadColors::RgbaU8(values) if component == 5121 => {
            values.map(|row| row.map(u16::from)).collect()
        }
        ReadColors::RgbaU16(values) if component == 5123 => values.collect(),
        _ => panic!("wrong color encoding for component type {component}"),
    };
    assert_eq!(raw.len(), count);
    assert!(
        raw.iter().flatten().copied().eq(0..=maximum),
        "wrong gltf-rs color sequence for component type {component}"
    );

    let report = importer()
        .unwrap()
        .with_mode(ImportMode::Strict)
        .read_bytes("all-codes.glb", &bytes)
        .unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Points);
    assert_eq!(primitive.colors.len(), 1);
    let colors = &primitive.colors[0];
    assert_eq!(colors.domain, AttributeDomain::Vertex);
    assert_normalized(&colors.values, &raw, maximum);
}
