mod common;

use baozi_core::{
    AuthoredTransform, LogicalMesh, Mat4, Node, Primitive, Quat, Scene, SceneSpace, TopologyKind,
    Vec3,
};
use baozi_export::{ExportErrorKind, ExportMode, ExportOptions};
use baozi_postprocess::{OptimizeGraph, Pipeline};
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
