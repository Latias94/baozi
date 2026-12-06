use baozi::scene::{LogicalMesh, MetadataValue, Node};
use baozi::session::{
    BaoziSessionHost, DeliverySpec, ExportSpec, HostExport, SessionControl, SessionHost,
};
use baozi::{Scene, SceneSpace, Severity};

use super::triangle;

fn export_scene(scene: &Scene, filename: &str) -> HostExport {
    BaoziSessionHost
        .export_scene(
            scene,
            &ExportSpec {
                filename: filename.into(),
                ..ExportSpec::default()
            },
            &DeliverySpec::default(),
            false,
            &SessionControl::default(),
        )
        .unwrap()
}

#[test]
fn export_propagates_the_severity_of_dropped_warnings() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle()]));
    scene.add_mesh_instance(node, mesh).unwrap();
    for index in 0..1025 {
        scene[node]
            .metadata
            .insert(format!("EXT_test_loss_{index}"), MetadataValue::Bool(true));
    }
    let exported = export_scene(&scene, "triangle.gltf");
    assert!(exported.diagnostics.diagnostics_truncated);
    assert_eq!(exported.diagnostics.diagnostics.len(), 1024);
    assert_eq!(
        exported.diagnostics.max_dropped_diagnostic_severity,
        Some(Severity::Warning)
    );
}

#[cfg(feature = "format-gltf")]
#[test]
fn gltf_round_trip_drops_only_mating_declarations_whose_placements_split() {
    use baozi::Mat4;
    use baozi::model::MatingRelation;
    use baozi::scene::{AuthoredTransform, NodeId, Primitive, TopologyKind};
    use baozi::session::mating;

    let mut source = Scene::new();
    source.space = SceneSpace::GLTF;
    let [_, target, child, other] = std::array::from_fn(|_| source.add_root_node(Node::new()));
    let mesh = source.add_mesh(LogicalMesh::new(vec![triangle()]));
    for node in [target, child, other] {
        source.add_mesh_instance(node, mesh).unwrap();
    }
    let relation = |target: NodeId, label: &str| {
        mating::exemption(MatingRelation {
            target_leaf_nodes: vec![target],
            child_leaf_nodes: vec![child],
            reference_node: target,
            plane_point_local: [0.0, 0.0, 0.0],
            plane_normal_local: [0.0, 0.0, 1.0],
            u_axis_local: [1.0, 0.0, 0.0],
            v_axis_local: [0.0, 1.0, 0.0],
            footprint_min_uv: [0.0, 0.0],
            footprint_max_uv: [1.0, 1.0],
            expected_gap_meters: 0.0,
            label: label.into(),
        })
    };
    let affected = relation(target, "affected");
    let unaffected = relation(other, "unaffected");
    mating::update_metadata(&mut source, &[affected.clone(), unaffected.clone()]);
    let control = SessionControl::default();

    for name in ["mating.gltf", "mating.glb"] {
        let round_trip = |scene: &Scene, extra_nodes| {
            let export = export_scene(scene, name);
            let warned = export.diagnostics.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == mating::UNMAPPED_CODE && diagnostic.severity == Severity::Warning
            });
            assert_eq!(warned, extra_nodes > 0);
            let imported = baozi::load_bytes(name, &export.assets.primary)
                .unwrap()
                .scene;
            assert_eq!(imported.nodes.len(), source.nodes.len() + extra_nodes);
            let (relations, invalid) =
                mating::read_metadata(&imported, true, &control.cancellation).unwrap();
            assert_eq!(invalid, 0);
            let expected = if extra_nodes > 0 {
                vec![unaffected.clone()]
            } else {
                vec![affected.clone(), unaffected.clone()]
            };
            assert_eq!(relations, expected);
        };

        let mut scene = source.clone();
        let zero_placements = scene.add_mesh_instance(target, mesh).unwrap();
        scene[zero_placements].instance_transforms = Some(Vec::new());
        let empty_mesh = scene.add_mesh(LogicalMesh::new(Vec::new()));
        scene.add_mesh_instance(target, empty_mesh).unwrap();
        let mut polygon = Primitive::new(
            TopologyKind::Polygons,
            vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]].into(),
        );
        polygon.polygon_face_sizes = Some(vec![3]);
        let degenerate_mesh = scene.add_mesh(LogicalMesh::new(vec![polygon]));
        scene.add_mesh_instance(target, degenerate_mesh).unwrap();
        round_trip(&scene, 0);

        scene[zero_placements].instance_transforms = None;
        round_trip(&scene, 1);

        let mut scene = source.clone();
        let instance = scene[target].mesh_instances[0];
        scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
        round_trip(&scene, 0);
        scene[instance].instance_transforms.as_mut().unwrap()[1] =
            AuthoredTransform::Matrix(Mat4::IDENTITY);
        round_trip(&scene, 2);
    }

    // A scene selection can compact the arena while extras still name source indices.
    let name = "mating.gltf";
    let exported = export_scene(&source, name);
    let mut document: serde_json::Value = serde_json::from_slice(&exported.assets.primary).unwrap();
    document["scenes"][0]["nodes"] = serde_json::json!([target.0, child.0, other.0]);
    let selected = baozi::load_bytes(name, &serde_json::to_vec(&document).unwrap())
        .unwrap()
        .scene;
    let (expected, invalid) =
        mating::read_metadata(&selected, true, &control.cancellation).unwrap();
    assert_eq!(invalid, 0);
    assert_eq!(expected.len(), 2);
    assert_eq!(selected.nodes[0].source_index, Some(target.0));
    let exported = export_scene(&selected, name);
    assert!(exported.diagnostics.diagnostics.is_empty());
    let imported = baozi::load_bytes(name, &exported.assets.primary)
        .unwrap()
        .scene;
    let (relations, invalid) =
        mating::read_metadata(&imported, true, &control.cancellation).unwrap();
    assert_eq!(invalid, 0);
    assert_eq!(relations, expected);
}
