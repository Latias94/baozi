use crate::common;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    MetadataValue, Node, NodeId, Scene, SceneSpace,
};
use baozi_export::{ExportMode, ExportOptions};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const VISIBILITY: &str = "KHR_node_visibility";
const VISIBILITY_EXTRAS: &str = "gltf.node_visibility.extras";
const POINTER: &str = "KHR_animation_pointer";

fn scene() -> Scene {
    Scene {
        space: SceneSpace::GLTF,
        ..Scene::default()
    }
}

fn visibility_path(node: NodeId) -> String {
    format!("/nodes/{}/extensions/{VISIBILITY}/visible", node.0)
}

fn visibility_channel(node: NodeId, times: Vec<f64>, values: Vec<bool>) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::Pointer(visibility_path(node)),
        AnimationInterpolation::Step,
        times,
        AnimationValues::Bool(values),
    )
}

fn export_json(scene: &Scene) -> Value {
    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "visibility.gltf",
            scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty());
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn static_visibility_is_optional_and_keeps_extension_extras_separate() {
    let mut scene = scene();
    let visible = scene.add_root_node(Node::new());
    let hidden = scene.add_root_node(Node::new());
    scene[hidden].visible = false;
    scene[hidden].metadata.insert(
        VISIBILITY.into(),
        MetadataValue::String(r#"{"visible":false}"#.into()),
    );
    let extras_only = scene.add_root_node(Node::new());
    scene[extras_only]
        .metadata
        .insert(VISIBILITY_EXTRAS.into(), MetadataValue::Null);
    scene[extras_only]
        .metadata
        .insert("extras".into(), MetadataValue::String("node extras".into()));

    let doc = export_json(&scene);
    let nodes = &doc["nodes"];
    assert!(nodes[visible.index()].get("extensions").is_none());
    assert_eq!(
        nodes[hidden.index()]["extensions"][VISIBILITY],
        json!({"visible": false})
    );
    assert_eq!(
        nodes[extras_only.index()]["extensions"][VISIBILITY],
        json!({"extras": null})
    );
    assert_eq!(nodes[extras_only.index()]["extras"], "node extras");
    assert_eq!(doc["extensionsUsed"], json!([VISIBILITY]));
    assert!(doc.get("extensionsRequired").is_none());
}

#[test]
fn visibility_pointers_author_the_base_and_write_step_unsigned_bytes() {
    let mut scene = scene();
    let visible = scene.add_root_node(Node::new());
    let hidden = scene.add_child_node(visible, Node::new()).unwrap();
    scene[hidden].visible = false;
    scene[hidden]
        .metadata
        .insert(VISIBILITY_EXTRAS.into(), MetadataValue::Bool(true));
    let cases = [
        (visible, true, vec![false, true, false], [0, 1, 0]),
        (hidden, false, vec![true, false, true], [1, 0, 1]),
    ];
    scene.add_animation(AnimationClip::new(
        2.0,
        cases
            .iter()
            .map(|(node, _, values, _)| {
                visibility_channel(*node, vec![0.0, 1.0, 2.0], values.clone())
            })
            .collect(),
    ));

    let doc = export_json(&scene);
    assert_eq!(doc["extensionsUsed"], json!([POINTER, VISIBILITY]));
    assert!(doc.get("extensionsRequired").is_none());
    assert_eq!(
        doc["nodes"][hidden.index()]["extensions"][VISIBILITY]["extras"],
        true
    );
    let uri = doc["buffers"][0]["uri"].as_str().unwrap();
    let bin = STANDARD.decode(uri.split_once(',').unwrap().1).unwrap();
    let animation = &doc["animations"][0];
    for (index, (node, base, _, bytes)) in cases.into_iter().enumerate() {
        let path = visibility_path(node);
        let channel = &animation["channels"][index];
        assert_eq!(
            channel["target"],
            json!({"path": "pointer", "extensions": {POINTER: {"pointer": &path}}})
        );
        assert_eq!(doc.pointer(&path), Some(&json!(base)));
        let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap() as usize];
        assert_eq!(sampler["interpolation"], "STEP");
        let accessor = &doc["accessors"][sampler["output"].as_u64().unwrap() as usize];
        assert_eq!(accessor["type"], "SCALAR");
        assert_eq!(accessor["componentType"], 5121);
        assert_eq!(accessor["count"], 3);
        assert!(!accessor["normalized"].as_bool().unwrap_or_default());
        let view = &doc["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        assert_eq!(view["byteLength"], 3);
        let offset = view["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(&bin[offset..offset + bytes.len()], &bytes);
    }
}

#[test]
fn an_omitted_visibility_sampler_does_not_extend_a_default_node() {
    let mut scene = scene();
    let node = scene.add_root_node(Node::new());
    let last = 1.0 + f64::EPSILON;
    scene.add_animation(AnimationClip::new(
        last,
        vec![visibility_channel(node, vec![1.0, last], vec![false, true])],
    ));

    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "visibility.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "gltf.animation_time_range")
    );
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(doc.get("animations").is_none());
    assert!(doc.get("extensionsUsed").is_none());
    assert!(doc["nodes"][0].get("extensions").is_none());
}
