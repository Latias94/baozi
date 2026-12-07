mod common;

use baozi_core::{
    CollisionRole, LogicalMesh, Node, Positions, Primitive, Scene, SceneSpace, TopologyKind,
};
use baozi_export::{ExportMode, ExportOptions};
use serde_json::{Value, json};

#[test]
fn exports_visible_cube_without_collision_proxies() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let proxy_node = scene.add_child_node(node, Node::new()).unwrap();
    scene[proxy_node].name = Some("proxy frame".into());

    let mut cube = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, 1.0],
        ]),
    );
    cube.indices = Some(vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 1, 2, 6, 1, 6, 5,
        3, 0, 4, 3, 4, 7,
    ]);
    let mut cube = LogicalMesh::new(vec![cube]);
    cube.name = Some("cube".into());
    let cube = scene.add_mesh(cube);
    let cube_instance = scene.add_mesh_instance(node, cube).unwrap();
    let reference = scene.clone();

    let mut polygon = Primitive::new(
        TopologyKind::Polygons,
        Positions::F32(vec![
            [0.0, 0.0, 0.0],
            [0.1, 0.0, 0.0],
            [0.1, 0.1, 0.0],
            [0.0, 0.1, 0.0],
        ]),
    );
    polygon.polygon_face_sizes = Some(vec![4]);
    let mut proxy = LogicalMesh::new(vec![polygon]);
    proxy.name = Some("proxy".into());
    let proxy = scene.add_mesh(proxy);
    let collision_only = scene.add_mesh_instance(proxy_node, proxy).unwrap();
    let shared_collision = scene.add_mesh_instance(proxy_node, cube).unwrap();
    scene[collision_only].collision_role = CollisionRole::Collision;
    scene[shared_collision].collision_role = CollisionRole::Collision;

    let exporter = common::exporter();
    let options = ExportOptions::new().with_mode(ExportMode::Strict);
    for role in [CollisionRole::Visual, CollisionRole::VisualAndCollision] {
        scene[cube_instance].collision_role = role;
        for format in ["cube.gltf", "cube.glb"] {
            let (bytes, report) = exporter
                .export_to_bytes_with(format, &scene, &options)
                .unwrap();
            let (expected, _) = exporter
                .export_to_bytes_with(format, &reference, &options)
                .unwrap();
            assert!(report.diagnostics.is_empty());
            assert!(bytes == expected, "different output for {format}, {role:?}");
            let json = if format.ends_with(".glb") {
                let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
                &bytes[20..20 + length]
            } else {
                &bytes[..]
            };
            let document: Value = serde_json::from_slice(json).unwrap();
            assert_eq!(document["meshes"].as_array().unwrap().len(), 1);
            assert_eq!(document["meshes"][0]["name"], "cube");
            assert_eq!(document["nodes"][0]["children"], json!([1]));
            assert_eq!(document["nodes"][1]["name"], "proxy frame");
            assert!(document["nodes"][1].get("mesh").is_none());
        }
    }
}
