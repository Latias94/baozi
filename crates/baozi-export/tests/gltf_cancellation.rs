#![cfg(feature = "format-gltf")]

use std::collections::BTreeMap;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    LogicalMesh, MeshId, Node, Primitive, Scene, SceneSpace, TopologyKind,
};
use baozi_export::{CancellationToken, ExportErrorKind, ExportMode, Exporter};

#[test]
fn cancellation_at_encode_prevents_gltf_publication() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        meshes: vec![LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Points,
            vec![[0.0_f32; 3]].into(),
        )])],
        ..Scene::default()
    };
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, MeshId(0)).unwrap();

    let token = CancellationToken::new();
    let cancel = token.clone();
    let exporter = Exporter::default()
        .with_cancellation(token)
        .with_progress(move |event| match event.stage {
            "encode" => cancel.cancel(),
            "publish" | "complete" => panic!("cancelled export reached {}", event.stage),
            _ => {}
        });
    let mut sink = BTreeMap::new();
    let error = exporter
        .export_to_sink("points.gltf", &scene, &mut sink)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert!(sink.is_empty());
}

#[test]
fn rounded_timestamp_collisions_are_checked_across_chunks() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::default()
    };
    let node = scene.add_root_node(Node::new());
    let mut timestamps: Vec<_> = (0..1024).map(f64::from).collect();
    timestamps[1] = 0.1;
    let last = timestamps.last().copied().unwrap().next_up();
    timestamps.push(last);
    let values = AnimationValues::Vec3(vec![[0.0; 3]; timestamps.len()]);
    scene.animations.push(AnimationClip::new(
        last,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            timestamps,
            values,
        )],
    ));

    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("animation.glb", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.animation_time_range",
            ..
        }
    ));
}
