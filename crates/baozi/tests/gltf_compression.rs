#![cfg(all(feature = "export", feature = "format-gltf"))]

use baozi::export::formats::GltfCompression;
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, LogicalMesh, MeshId, MeshInstance, MeshInstanceId, Node, NodeId, Primitive,
    TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute,
};
use baozi::{ExportErrorKind, ExportMode, Exporter, ImportMode, Importer, Scene, SceneSpace};
use serde_json::Value;

const MESHOPT: &str = "EXT_meshopt_compression";
const QUANTIZATION: &str = "KHR_mesh_quantization";
const QUANTIZATION_LOSS: &str = "gltf.quantization";
const NORMAL: [f32; 3] = [0.6, 0.0, 0.8];
const OUTPUTS: [&str; 2] = ["scene.glb", "scene.gltf"];

#[test]
fn lenient_encodings_roundtrip_with_the_strict_importer() {
    let scene = grid_scene(Some(NORMAL));
    for output in OUTPUTS {
        for (compression, quantized, meshopt) in [
            (GltfCompression::None, false, false),
            (GltfCompression::Quantized, true, false),
            (GltfCompression::Meshopt, true, true),
        ] {
            let (bytes, report) = Exporter::default()
                .with_mode(ExportMode::Lenient)
                .with_option(compression)
                .export_to_bytes(output, &scene)
                .unwrap();
            assert_eq!(report.diagnostics.len(), usize::from(quantized));
            assert!(
                report
                    .diagnostics
                    .iter()
                    .all(|d| d.code == QUANTIZATION_LOSS)
            );

            let document = document(output, &bytes);
            assert_declared(&document, QUANTIZATION, quantized);
            assert_declared(&document, MESHOPT, meshopt);
            let attributes = &document["meshes"][0]["primitives"][0]["attributes"];
            let normal = &document["accessors"][index(&attributes["NORMAL"])];
            if quantized {
                assert_eq!(normal["componentType"], 5122);
                assert_eq!(normal["normalized"], true);
            } else {
                assert_eq!(normal["componentType"], 5126);
            }
            if meshopt {
                let view = &document["bufferViews"][index(&normal["bufferView"])];
                assert_eq!(view["extensions"][MESHOPT]["filter"], "OCTAHEDRAL");
            }

            let actual = read_strict(output, &bytes);
            assert_geometry(&actual, &scene);
            let normals = actual.meshes[0].primitives[0].normals.as_ref().unwrap();
            assert_eq!(normals.domain, AttributeDomain::Vertex);
            assert_eq!(
                normals.values.len(),
                scene.meshes[0].primitives[0].positions.len()
            );
            for &normal in &normals.values {
                assert_eq!(normal != NORMAL, quantized, "{output}: {compression:?}");
                for (actual, expected) in normal.into_iter().zip(NORMAL) {
                    assert!((actual - expected).abs() <= 0.0001, "{normal:?}");
                }
            }
        }
    }
}

#[test]
fn strict_encodings_reject_direction_precision_loss_before_writing() {
    let scene = grid_scene(Some(NORMAL));
    for compression in [GltfCompression::Quantized, GltfCompression::Meshopt] {
        let mut written = Vec::new();
        let error = Exporter::default()
            .with_mode(ExportMode::Strict)
            .with_option(compression)
            .export_to_writer("scene.glb", &scene, &mut written)
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: QUANTIZATION_LOSS,
                    ..
                }
            ),
            "{compression:?}: {error}"
        );
        assert!(written.is_empty(), "{compression:?}");
    }
}

#[test]
fn compressed_attributes_and_animation_rotations_preserve_sample_precision() {
    let mut scene = grid_scene(None);
    let primitive = &mut scene.meshes[0].primitives[0];
    // Every position has the same maximum component, so the lanes share an exponent.
    primitive.positions = primitive
        .positions
        .as_f32()
        .unwrap()
        .iter()
        .map(|&[x, y, _]| [x, y, 16.0])
        .collect::<Vec<_>>()
        .into();
    let uv_rows = [[0.0, 1.0], [0.5, 0.75]];
    primitive.texcoords = uv_rows
        .map(|uv| {
            TexcoordChannel::new(
                AttributeDomain::Vertex,
                TexcoordValues::Vec2(vec![uv; primitive.positions.len()]),
            )
        })
        .into();
    const KEY_COUNT: usize = 32;
    let rotations = [
        ([0.0, 0.0, 0.0, 1.0], true),
        ([0.0, 0.0, 0.0, -1.0], false),
        ([0.0, 0.6, 0.0, 0.8], false),
    ];
    for (sample, _) in rotations {
        scene.animations.push(AnimationClip::new(
            (KEY_COUNT - 1) as f64,
            vec![AnimationChannel::new(
                AnimationTarget::NodeRotation(NodeId(0)),
                AnimationInterpolation::Slerp,
                (0..KEY_COUNT).map(|key| key as f64).collect(),
                AnimationValues::Quat(vec![sample; KEY_COUNT]),
            )],
        ));
    }
    for compression in [GltfCompression::Quantized, GltfCompression::Meshopt] {
        let output = "scene.glb";
        let (bytes, report) = Exporter::default()
            .with_mode(ExportMode::Strict)
            .with_option(compression)
            .export_to_bytes(output, &scene)
            .unwrap_or_else(|error| panic!("{compression:?}: {error}"));
        assert!(report.diagnostics.is_empty());
        let document = document(output, &bytes);
        let accessor = |id: &Value| &document["accessors"][index(id)];
        let encoding = |accessor: &Value| {
            let view = index(&accessor["bufferView"]);
            &document["bufferViews"][view]["extensions"][MESHOPT]
        };
        let meshopt = compression == GltfCompression::Meshopt;
        let attributes = &document["meshes"][0]["primitives"][0]["attributes"];
        let position = accessor(&attributes["POSITION"]);
        assert_eq!(position["componentType"], 5126);
        if meshopt {
            assert_eq!(encoding(position)["filter"], "EXPONENTIAL");
        }
        let exact_uv = accessor(&attributes["TEXCOORD_0"]);
        assert_eq!(exact_uv["componentType"], 5123);
        assert_eq!(exact_uv["normalized"], true);
        let float_uv = accessor(&attributes["TEXCOORD_1"]);
        assert_eq!(float_uv["componentType"], 5126);
        for (clip, (_, exact)) in rotations.into_iter().enumerate() {
            let rotation = accessor(&document["animations"][clip]["samplers"][0]["output"]);
            let component = if meshopt && exact { 5122 } else { 5126 };
            assert_eq!(rotation["componentType"], component, "clip {clip}");
            if meshopt {
                assert_eq!(encoding(rotation)["mode"], "ATTRIBUTES", "clip {clip}");
                if exact {
                    assert_eq!(encoding(rotation)["filter"], "QUATERNION", "clip {clip}");
                }
            }
        }

        let actual = read_strict(output, &bytes);
        assert_geometry(&actual, &scene);
        let primitive = &actual.meshes[0].primitives[0];
        assert_eq!(primitive.texcoords.len(), uv_rows.len());
        for (set, (channel, expected)) in primitive.texcoords.iter().zip(uv_rows).enumerate() {
            assert_eq!(channel.domain, AttributeDomain::Vertex);
            let TexcoordValues::Vec2(values) = &channel.values else {
                panic!("expected two-component TEXCOORD_{set}");
            };
            assert_eq!(values.len(), primitive.positions.len());
            for value in values {
                assert_eq!(*value, expected, "{compression:?}: TEXCOORD_{set}");
            }
        }
        assert_eq!(actual.animations.len(), rotations.len());
        for (clip, (sample, _)) in actual.animations.iter().zip(rotations) {
            let AnimationValues::Quat(values) = &clip.channels[0].values else {
                panic!("expected rotation samples");
            };
            assert_eq!(values.len(), KEY_COUNT);
            for value in values {
                assert_eq!(value.map(f32::to_bits), sample.map(f32::to_bits));
            }
        }
    }
}

#[test]
fn strict_meshopt_preserves_raw_geometry_and_uses_a_placeholder_buffer() {
    let scene = grid_scene(None);
    let exporter = Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(GltfCompression::Meshopt);
    for output in OUTPUTS {
        let (bytes, report) = exporter.export_to_bytes(output, &scene).unwrap();
        assert!(report.diagnostics.is_empty(), "{output}: {report:?}");
        let document = document(output, &bytes);
        assert_declared(&document, MESHOPT, true);
        assert_declared(&document, QUANTIZATION, false);

        let primitives = document["meshes"][0]["primitives"].as_array().unwrap();
        let compression_mode = |accessor: &Value| {
            let view = index(&document["accessors"][index(accessor)]["bufferView"]);
            &document["bufferViews"][view]["extensions"][MESHOPT]["mode"]
        };
        assert_eq!(
            compression_mode(&primitives[0]["attributes"]["POSITION"]),
            "ATTRIBUTES"
        );
        for (primitive, expected) in primitives.iter().zip(["TRIANGLES", "INDICES", "INDICES"]) {
            assert_eq!(
                compression_mode(&primitive["indices"]),
                expected,
                "{output}"
            );
        }

        let buffers = document["buffers"].as_array().unwrap();
        let (fallback_id, fallback) = buffers
            .iter()
            .enumerate()
            .find(|(_, buffer)| buffer["extensions"][MESHOPT]["fallback"] == true)
            .expect("meshopt fallback buffer");
        assert!(fallback_id > 0 && fallback.get("uri").is_none());
        for view in document["bufferViews"].as_array().unwrap() {
            let source_buffer = index(&view["buffer"]);
            if let Some(compressed) = view["extensions"].get(MESHOPT) {
                let physical_buffer = index(&compressed["buffer"]);
                assert_eq!(source_buffer, fallback_id);
                assert_ne!(physical_buffer, fallback_id);
                assert_eq!(
                    index(&compressed["count"]) * index(&compressed["byteStride"]),
                    index(&view["byteLength"])
                );
                for (range, buffer) in [(view, fallback), (compressed, &buffers[physical_buffer])] {
                    let offset = range["byteOffset"].as_u64().unwrap_or(0) as usize;
                    assert!(offset + index(&range["byteLength"]) <= index(&buffer["byteLength"]));
                }
            } else {
                assert_ne!(source_buffer, fallback_id);
            }
        }
        assert_geometry(&read_strict(output, &bytes), &scene);
    }
}

fn grid_scene(normal: Option<[f32; 3]>) -> Scene {
    const SIDE: u16 = 16;
    let positions: Vec<_> = (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| [f32::from(x), f32::from(y), -0.0_f32]))
        .collect();
    let side = u32::from(SIDE);
    let count = side * side;
    let mut triangles = Primitive::new(TopologyKind::Triangles, positions.clone().into());
    triangles.indices = Some(
        (0..side - 1)
            .flat_map(|y| {
                (0..side - 1).flat_map(move |x| {
                    let a = y * side + x;
                    [a, a + 1, a + side, a + 1, a + side + 1, a + side]
                })
            })
            .collect(),
    );
    triangles.normals =
        normal.map(|row| TypedAttribute::new(AttributeDomain::Vertex, vec![row; positions.len()]));
    let mut lines = Primitive::new(TopologyKind::Lines, positions.clone().into());
    lines.indices = Some((0..count).rev().collect());
    let mut points = Primitive::new(TopologyKind::Points, positions.into());
    points.indices = Some((1..count).step_by(2).collect());
    let mut node = Node::new();
    node.mesh_instances.push(MeshInstanceId(0));
    Scene {
        space: SceneSpace::GLTF,
        roots: vec![NodeId(0)],
        nodes: vec![node],
        meshes: vec![LogicalMesh::new(vec![triangles, lines, points])],
        mesh_instances: vec![MeshInstance::new(MeshId(0), NodeId(0))],
        ..Scene::default()
    }
}

fn read_strict(name: &str, bytes: &[u8]) -> Scene {
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(name, bytes)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    assert!(
        report.diagnostics.is_empty(),
        "{name}: {:?}",
        report.diagnostics
    );
    report.scene
}

fn assert_geometry(actual: &Scene, expected: &Scene) {
    assert_eq!(actual.mesh_instances.len(), 1);
    let actual = &actual.meshes[0].primitives;
    let expected = &expected.meshes[0].primitives;
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(expected) {
        assert_eq!(actual.topology, expected.topology);
        assert_eq!(actual.indices, expected.indices);
        let actual = actual.positions.as_f32().unwrap();
        let expected = expected.positions.as_f32().unwrap();
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(expected) {
            assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
        }
    }
}

fn document(name: &str, bytes: &[u8]) -> Value {
    let json = if name.ends_with(".glb") {
        assert_eq!(&bytes[..4], b"glTF");
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        &bytes[20..20 + length]
    } else {
        bytes
    };
    serde_json::from_slice(json).unwrap()
}

fn assert_declared(document: &Value, extension: &str, expected: bool) {
    for field in ["extensionsUsed", "extensionsRequired"] {
        let declared = document[field]
            .as_array()
            .is_some_and(|extensions| extensions.iter().any(|value| value == extension));
        assert_eq!(declared, expected, "{field}: {extension}");
    }
}

fn index(value: &Value) -> usize {
    value.as_u64().expect("unsigned glTF field") as usize
}
