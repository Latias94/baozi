use std::ops::RangeInclusive;

use baozi_core::{AnimationValues, AttributeDomain, TopologyKind};
use baozi_gltf_conformance_consumer::importer;
use baozi_import::ImportMode;
use gltf::animation::util::{MorphTargetWeights, ReadOutputs};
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

#[test]
fn normalized_i8_matches_every_rational_at_zero_ulp() {
    let packed = (i8::MIN..=i8::MAX).flat_map(i8::to_le_bytes).collect();
    check_signed_normalization(5120, i16::from(i8::MIN)..=i16::from(i8::MAX), packed);
}

#[test]
fn normalized_i16_matches_every_rational_at_zero_ulp() {
    let packed = (i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
    check_signed_normalization(5122, i16::MIN..=i16::MAX, packed);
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

fn check_signed_normalization(component: u16, codes: RangeInclusive<i16>, mut binary: Vec<u8>) {
    let count = codes.clone().count();
    let maximum = *codes.end();
    let times_offset = binary.len();
    binary.extend((0..count).flat_map(|time| (time as f32).to_le_bytes()));
    let times_bytes = binary.len() - times_offset;
    let position_offset = binary.len();
    binary.extend([0; 12]);
    let delta_offset = binary.len();
    binary.extend([1.0_f32, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes));
    let buffer_bytes = binary.len();
    let end = count - 1;
    let document = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "scene": 0,
            "scenes": [{{"nodes": [0]}}],
            "nodes": [{{"mesh": 0}}],
            "meshes": [{{"primitives": [{{
                "mode": 0, "attributes": {{"POSITION": 2}}, "targets": [{{"POSITION": 3}}]
            }}]}}],
            "animations": [{{
                "samplers": [{{"input": 1, "output": 0}}],
                "channels": [{{"sampler": 0, "target": {{"node": 0, "path": "weights"}}}}]
            }}],
            "buffers": [{{"byteLength": {buffer_bytes}}}],
            "bufferViews": [
                {{"buffer": 0, "byteLength": {times_offset}}},
                {{"buffer": 0, "byteOffset": {times_offset}, "byteLength": {times_bytes}}},
                {{"buffer": 0, "byteOffset": {position_offset}, "byteLength": 12, "target": 34962}},
                {{"buffer": 0, "byteOffset": {delta_offset}, "byteLength": 12, "target": 34962}}
            ],
            "accessors": [
                {{"bufferView": 0, "componentType": {component}, "normalized": true,
                    "count": {count}, "type": "SCALAR"}},
                {{"bufferView": 1, "componentType": 5126, "count": {count}, "type": "SCALAR",
                    "min": [0], "max": [{end}]}},
                {{"bufferView": 2, "componentType": 5126, "count": 1, "type": "VEC3",
                    "min": [0, 0, 0], "max": [0, 0, 0]}},
                {{"bufferView": 3, "componentType": 5126, "count": 1, "type": "VEC3",
                    "min": [1, 0, 0], "max": [1, 0, 0]}}
            ]
        }}"#
    );
    let bytes = glb(&document, &binary);
    let reference = gltf::Gltf::from_slice(&bytes).unwrap();
    let source_animation = reference.animations().next().unwrap();
    let source_channel = source_animation.channels().next().unwrap();
    assert!(source_channel.sampler().output().normalized());
    let reader = source_channel.reader(|buffer| {
        assert_eq!(buffer.index(), 0);
        reference.blob.as_deref()
    });
    let ReadOutputs::MorphTargetWeights(weights) = reader.read_outputs().unwrap() else {
        panic!("expected morph weight keys");
    };
    let raw: Vec<_> = match weights {
        MorphTargetWeights::I8(values) if component == 5120 => values.map(i16::from).collect(),
        MorphTargetWeights::I16(values) if component == 5122 => values.collect(),
        _ => panic!("wrong morph weight encoding for component type {component}"),
    };
    assert!(raw.iter().copied().eq(codes));

    let report = importer()
        .unwrap()
        .with_mode(ImportMode::Strict)
        .read_bytes("signed-codes.glb", &bytes)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let AnimationValues::MorphWeights {
        target_count,
        values,
    } = &report.scene.animations[0].channels[0].values
    else {
        panic!("expected morph weight samples");
    };
    assert_eq!(*target_count, 1);
    assert_eq!(values.len(), raw.len());
    for (key, (&value, code)) in values.iter().zip(raw).enumerate() {
        let expected = (f32::from(code) / f32::from(maximum)).max(-1.0);
        assert_eq!(
            value.to_bits(),
            expected.to_bits(),
            "clamped {code}/{maximum} at morph key {key}"
        );
    }
}
