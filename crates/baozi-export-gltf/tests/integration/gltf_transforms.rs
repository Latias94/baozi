use crate::common;

use baozi_core::{
    AuthoredTransform, InfluenceRows, LogicalMesh, Mat4, Node, Primitive, Quat, Scene, SceneSpace,
    Skin, SkinId, TopologyKind, Vec3,
};
use baozi_export::{ExportErrorKind, ExportMode, ExportOptions};
use baozi_postprocess::{OptimizeGraph, Pipeline};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

fn scene(matrix: Mat4) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut node = Node::new();
    node.transform = AuthoredTransform::Matrix(matrix);
    scene.add_root_node(node);
    scene
}

#[test]
fn node_rotation_export_bounds_components_and_preserves_valid_precision() {
    let mut scene = scene(Mat4::IDENTITY);
    let unmodified = [0.5, 0.5, 0.5, 0.500_000_5];
    let near_unit = [0.0, 0.0, 0.0, 0.999_999_4];
    let exporter = common::exporter();
    let options = ExportOptions::new().with_mode(ExportMode::Strict);
    for (input, expected) in [
        ([0.0, 0.0, 0.0, 1.000_000_1], [0.0, 0.0, 0.0, 1.0]),
        ([-1.000_000_1, 0.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0]),
        (unmodified, unmodified),
        (near_unit, near_unit),
    ] {
        scene.nodes[0].transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::from(input),
            scale: Vec3::ONE,
        };
        for name in ["rotation.gltf", "rotation.glb"] {
            let (bytes, report) = exporter
                .export_to_bytes_with(name, &scene, &options)
                .unwrap();
            assert!(report.diagnostics.is_empty());
            let json_bytes = if name.ends_with(".glb") {
                assert_eq!(&bytes[..4], b"glTF");
                assert_eq!(&bytes[16..20], b"JSON");
                let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
                &bytes[20..20 + len]
            } else {
                &bytes
            };
            let doc: Value = serde_json::from_slice(json_bytes).unwrap();
            let rotation =
                serde_json::from_value::<[f32; 4]>(doc["nodes"][0]["rotation"].clone()).unwrap();
            assert_eq!(
                rotation.map(f32::to_bits),
                expected.map(f32::to_bits),
                "{name}"
            );
        }
    }
}

#[test]
fn sheared_matrix_is_a_strict_loss_and_lenient_export_writes_trs() {
    let scene = scene(Mat4::from_cols_array_2d([
        [1.0, 0.0, 0.0, 0.0],
        [0.5, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [7.0, 8.0, 9.0, 1.0],
    ]));
    let exporter = common::exporter();
    let options = ExportOptions::new();
    let error = exporter
        .export_to_bytes_with(
            "shear.gltf",
            &scene,
            &options.clone().with_mode(ExportMode::Strict),
        )
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.node_shear",
            ..
        }
    ));

    let (bytes, report) = exporter
        .export_to_bytes_with(
            "shear.gltf",
            &scene,
            &options.with_mode(ExportMode::Lenient),
        )
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.node_shear");
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["nodes"][0], json!({"translation": [7.0, 8.0, 9.0]}));
}

#[test]
fn strict_export_accepts_optimized_nonuniform_scale_and_child_rotation() {
    let mut scene = scene(Mat4::from_trs(
        Vec3::ZERO,
        Quat::IDENTITY,
        [2.0, 1.0, 1.0].into(),
    ));
    let parent = scene.roots[0];
    let (sin, cos) = std::f32::consts::FRAC_PI_8.sin_cos();
    let mut child = Node::new();
    child.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::from_xyzw(0.0, 0.0, sin, cos),
        scale: Vec3::ONE,
    };
    let child = scene.add_child_node(parent, child).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )]));
    scene.add_mesh_instance(child, mesh).unwrap();

    Pipeline::new()
        .with(OptimizeGraph::default())
        .run(&mut scene)
        .unwrap();

    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "optimized.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["nodes"][0]["children"], json!([1]));
    assert!(doc["nodes"][1]["rotation"].is_array());
    assert_eq!(doc["nodes"][1]["mesh"], 0);
}

#[test]
fn strict_export_represents_zero_scale_as_explicit_trs() {
    let scene = scene(Mat4::from_cols_array_2d([
        [0.0; 4],
        [0.0, 2.0, 0.0, 0.0],
        [0.0, 0.0, 3.0, 0.0],
        [7.0, 8.0, 9.0, 1.0],
    ]));
    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "zero-scale.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        doc["nodes"][0],
        json!({"scale": [0.0, 2.0, 3.0], "translation": [7.0, 8.0, 9.0]})
    );
}

#[test]
fn strict_export_keeps_both_skinned_matrix_translations() {
    let mut scene = scene(Mat4::IDENTITY);
    let owner = scene.roots[0];
    let joint = scene.add_root_node(Node::new());
    scene
        .skins
        .push(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.influences = Some(InfluenceRows {
        offsets: vec![0, 1, 2, 3],
        joints: vec![0; 3],
        weights: vec![1.0; 3],
    });
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(owner, mesh).unwrap();
    let placements = [[2.0, 3.0, 4.0], [-5.0, 6.0, 7.0]];
    scene[instance].skin = Some(SkinId(0));
    scene[instance].instance_transforms = Some(
        placements
            .into_iter()
            .map(|translation| {
                AuthoredTransform::Matrix(Mat4::from_trs(
                    translation.into(),
                    Quat::IDENTITY,
                    Vec3::ONE,
                ))
            })
            .collect(),
    );

    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "skinned-instances.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let host = &doc["nodes"][0];
    assert_eq!(host["skin"], 0);
    let attributes = &host["extensions"]["EXT_mesh_gpu_instancing"]["attributes"];
    let translations = &doc["accessors"][attributes["TRANSLATION"].as_u64().unwrap() as usize];
    assert_eq!(translations["count"], 2);
    let view = &doc["bufferViews"][translations["bufferView"].as_u64().unwrap() as usize];
    let offset = view["byteOffset"].as_u64().unwrap() as usize;
    let uri = doc["buffers"][0]["uri"].as_str().unwrap();
    let bin = STANDARD.decode(uri.split_once(',').unwrap().1).unwrap();
    let actual = bin[offset..offset + 24].as_chunks::<4>().0;
    let expected = placements.into_iter().flatten().map(f32::to_le_bytes);
    assert!(actual.iter().copied().eq(expected));
}
