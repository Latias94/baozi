use super::*;

#[test]
fn winding_only_changes_are_reported_in_summary_and_sampled_world_faces() {
    let dir = tempfile::tempdir().unwrap();
    write_indexed_triangle(dir.path(), "left", [0, 1, 2], false);
    write_indexed_triangle(dir.path(), "right", [0, 2, 1], false);
    for options in [
        &["--json"][..],
        &["--json", "--pose-at", "0", "--tolerance", "0"][..],
    ] {
        let comparison = report(run(dir.path(), "left.gltf", "right.gltf", options), 3);
        assert_eq!(comparison["equal"], false);
        assert_eq!(comparison["scope"][0], "summary");
        assert_eq!(comparison["scope"][1], "connectivity");
        let differences = comparison["differences"].as_array().unwrap();
        assert!(differences.iter().any(|entry| {
            entry["path"]
                .as_str()
                .unwrap()
                .starts_with("meshes[0].primitives[0].connectivity")
        }));
        if options.len() > 1 {
            assert_eq!(comparison["scope"][2], "pose_at");
            assert!(differences.iter().any(|entry| {
                let path = entry["path"].as_str().unwrap();
                path.starts_with("pose.") && path.contains(".connectivity")
            }));
        }
    }
}

#[test]
fn pose_compares_reflected_front_faces_even_when_all_world_positions_match() {
    let dir = tempfile::tempdir().unwrap();
    write_indexed_triangle(dir.path(), "left", [0, 1, 2], false);
    write_indexed_triangle(dir.path(), "right", [0, 1, 2], true);
    let summary = run(dir.path(), "left.gltf", "right.gltf", &["--json"]);
    assert_eq!(report(summary, 0)["equal"], true);
    let sample = run(
        dir.path(),
        "left.gltf",
        "right.gltf",
        &["--json", "--pose-at", "0", "--tolerance", "0"],
    );
    let comparison = report(sample, 3);
    let differences = comparison["differences"].as_array().unwrap();
    assert!(!differences.is_empty());
    assert!(differences.iter().all(|entry| {
        let path = entry["path"].as_str().unwrap();
        path.starts_with("pose.") && path.contains(".connectivity")
    }));
}

#[test]
fn pose_compares_reflected_polygon_winding_with_identical_positions() {
    let dir = tempfile::tempdir().unwrap();
    let quad = r#"#usda 1.0
(
    defaultPrim = "Quad"
    metersPerUnit = 1
    upAxis = "Y"
)
def Mesh "Quad" {
    uniform token subdivisionScheme = "none"
    double3 xformOp:scale = (1, 1, 1)
    uniform token[] xformOpOrder = ["xformOp:scale"]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
    point3f[] points = [(0, 0, 0), (0, 1, 0), (0, 1, 1), (0, 0, 1)]
}
"#;
    fs::write(dir.path().join("quad.usda"), quad).unwrap();
    fs::write(
        dir.path().join("reflected.usda"),
        quad.replace("(1, 1, 1)", "(-1, 1, 1)"),
    )
    .unwrap();
    let diff = report(
        run(
            dir.path(),
            "quad.usda",
            "reflected.usda",
            &["--json", "--pose-at", "0", "--tolerance", "0"],
        ),
        3,
    );
    assert!(diff["differences"].as_array().unwrap().iter().all(|row| {
        row["path"]
            .as_str()
            .unwrap()
            .starts_with("pose.mesh_instances[0].placements[0].primitives[0].connectivity")
    }));
}

#[test]
fn pose_compares_the_face_counts_of_the_meshes_actually_placed() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut first = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ]
        .into(),
    );
    first.indices = Some(vec![0, 1, 2, 2, 1, 3]);
    let mut second = first.clone();
    second.indices.as_mut().unwrap().truncate(3);
    let two_faces = scene.add_mesh(LogicalMesh::new(vec![first]));
    let one_face = scene.add_mesh(LogicalMesh::new(vec![second]));
    let keep_first = scene.add_root_node(Node::new());
    let keep_second = scene.add_root_node(Node::new());
    let changed = scene.add_root_node(Node::new());
    scene.add_mesh_instance(keep_first, two_faces).unwrap();
    scene.add_mesh_instance(keep_second, one_face).unwrap();
    let placement = scene.add_mesh_instance(changed, two_faces).unwrap();
    write_diff_scene(dir.path(), "left.glb", &scene);
    scene[placement].mesh = one_face;
    write_diff_scene(dir.path(), "right.glb", &scene);

    let summary = run(dir.path(), "left.glb", "right.glb", &["--json"]);
    assert_eq!(report(summary, 0)["equal"], true);
    let sampled = run(
        dir.path(),
        "left.glb",
        "right.glb",
        &["--json", "--pose-at", "0"],
    );
    let sampled = report(sampled, 3);
    assert!(
        sampled["differences"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                let path = entry["path"].as_str().unwrap();
                path.starts_with("pose.")
                    && path.ends_with(".face_count")
                    && entry["left"] == 2
                    && entry["right"] == 1
            })
    );
}

#[test]
fn pose_does_not_reverse_skin_faces_from_the_mesh_node_transform() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].into(),
    );
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let joint = scene.add_root_node(Node::new());
    let node = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    write_diff_scene(dir.path(), "left.glb", &scene);
    scene[node].transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    write_diff_scene(dir.path(), "right.glb", &scene);

    let sampled = run(
        dir.path(),
        "left.glb",
        "right.glb",
        &["--json", "--pose-at", "0"],
    );
    assert_eq!(report(sampled, 0)["equal"], true);
}

pub(super) fn write_diff_scene(dir: &Path, name: &str, scene: &Scene) {
    Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_file(dir.join(name), scene)
        .unwrap();
}

pub(super) fn write_indexed_triangle(dir: &Path, stem: &str, indices: [u16; 3], reflected: bool) {
    let extent = if reflected { -1.0_f32 } else { 1.0_f32 };
    let positions = [0.0, 0.0, 0.0, extent, 0.0, 0.0, 0.0, 1.0, 0.0];
    let buffer = format!("{stem}.bin");
    let bytes: Vec<_> = positions
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .chain(indices.into_iter().flat_map(u16::to_le_bytes))
        .collect();
    fs::write(dir.join(&buffer), bytes).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}],
        "scene": 0,
        "nodes": [{"mesh": 0, "scale": [extent, 1, 1]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"uri": buffer, "byteLength": 42}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [extent.min(0.0), 0, 0], "max": [extent.max(0.0), 1, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    fs::write(dir.join(format!("{stem}.gltf")), gltf.to_string()).unwrap();
}
