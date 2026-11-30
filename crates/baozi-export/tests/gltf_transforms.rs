#![cfg(feature = "format-gltf")]

use baozi_core::{AuthoredTransform, Mat4, Node, Scene, SceneSpace};
use baozi_export::{ExportErrorKind, ExportMode, ExportOptions, Exporter};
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
    let exporter = Exporter::default();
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
fn strict_export_represents_zero_scale_as_explicit_trs() {
    let scene = scene(Mat4::from_cols_array_2d([
        [0.0; 4],
        [0.0, 2.0, 0.0, 0.0],
        [0.0, 0.0, 3.0, 0.0],
        [7.0, 8.0, 9.0, 1.0],
    ]));
    let (bytes, report) = Exporter::default()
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
