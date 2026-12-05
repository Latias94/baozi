use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::scene::{
    AuthoredTransform, InfluenceRows, LogicalMesh, MorphDelta, MorphTargetDeltas, MorphTargetInfo,
    Node, Primitive, Skin, TopologyKind,
};
use baozi::{ExportMode, Exporter, Mat4, Quat, Scene, SceneSpace, Vec3};
use serde_json::{Value, json};

const OBJ_VERTICES: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";

fn run(dir: &Path, left: &str, right: &str, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(["diff", left, right])
        .args(options)
        .output()
        .expect("baozi starts")
}

fn report(output: Output, code: i32) -> Value {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("one JSON report")
}

#[test]
fn equivalent_assets_return_success_in_text_and_json() {
    let dir = tempfile::tempdir().unwrap();
    // OBJ normals belong to face corners, even when all corners share one normal.
    let triangle = format!("{OBJ_VERTICES}vn 0 0 1\nf 1//1 2//1 3//1\n");
    fs::write(dir.path().join("left.obj"), &triangle).unwrap();
    fs::write(
        dir.path().join("right.obj"),
        format!("# The same geometry\n{triangle}"),
    )
    .unwrap();

    let text = run(dir.path(), "left.obj", "right.obj", &[]);
    assert!(text.status.success(), "{text:?}");
    assert!(text.stderr.is_empty(), "{text:?}");
    assert_eq!(text.stdout, b"Scenes match.\n");

    let json = run(
        dir.path(),
        "left.obj",
        "right.obj",
        &["--json", "--pose-at", "0.5"],
    );
    assert_eq!(
        report(json, 0),
        json!({"equal": true, "scope": ["summary", "connectivity", "pose_at"], "differences": []})
    );
}

#[test]
fn diff_reports_authored_node_visibility() {
    let dir = tempfile::tempdir().unwrap();
    let visible = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Assembly", "children": [1]}, {"name": "Part"}]
    });
    let mut hidden = visible.clone();
    hidden["extensionsUsed"] = json!(["KHR_node_visibility"]);
    hidden["nodes"][0]["extensions"] = json!({"KHR_node_visibility": {"visible": false}});
    fs::write(dir.path().join("visible.gltf"), visible.to_string()).unwrap();
    fs::write(dir.path().join("hidden.gltf"), hidden.to_string()).unwrap();

    let output = run(dir.path(), "visible.gltf", "hidden.gltf", &["--json"]);
    assert_eq!(
        report(output, 3),
        json!({
            "equal": false,
            "scope": ["summary", "connectivity"],
            "differences": [{"path": "nodes[0].visible", "left": true, "right": false}]
        })
    );

    let output = run(dir.path(), "visible.gltf", "hidden.gltf", &[]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_eq!(
        output.stdout,
        b"Scenes differ.\n  nodes[0].visible: true -> false\n"
    );
}

#[test]
fn diff_reports_each_changed_boolean_animation_key() {
    let dir = tempfile::tempdir().unwrap();
    let clip = include_str!("../../../fuzz/corpus/gltf_import/node_visibility.gltf");
    fs::write(dir.path().join("reveal.gltf"), clip).unwrap();
    fs::write(
        dir.path().join("hidden.gltf"),
        clip.replace("AAAAAAAAgD8A/w==", "AAAAAAAAgD8AAA=="),
    )
    .unwrap();
    let difference = report(
        run(dir.path(), "reveal.gltf", "hidden.gltf", &["--json"]),
        3,
    );
    assert_eq!(
        difference["differences"],
        json!([{"path": "animations[0].channels[0].values[1]", "left": true, "right": false}])
    );
}

#[test]
fn diff_reports_effective_visibility_when_only_a_mesh_ancestor_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut document: Value = serde_json::from_str(include_str!(
        "../../../fuzz/corpus/gltf_import/node_visibility.gltf"
    ))
    .unwrap();
    document.as_object_mut().unwrap().remove("animations");
    document["scenes"][0]["nodes"] = json!([0, 1]);
    document["nodes"] = json!([
        {"children": [2], "extensions": {"KHR_node_visibility": {"visible": false}}},
        {},
        {"mesh": 0}
    ]);
    fs::write(dir.path().join("hidden.gltf"), document.to_string()).unwrap();
    document["nodes"][0]
        .as_object_mut()
        .unwrap()
        .remove("children");
    document["nodes"][1]["children"] = json!([2]);
    fs::write(dir.path().join("shown.gltf"), document.to_string()).unwrap();

    let diff = report(run(dir.path(), "hidden.gltf", "shown.gltf", &["--json"]), 3);
    assert_eq!(
        diff["differences"],
        json!([{"path": "mesh_instances[0].effective_visibility", "left": false, "right": true}])
    );
}

#[test]
fn compares_sampled_usd_skin_across_text_binary_and_package() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for right in ["animated_skin.usdc", "animated_skin.usdz"] {
        let output = run(
            &fixtures,
            "animated_skin.usda",
            right,
            &["--json", "--pose-at", "0.5"],
        );
        assert_eq!(
            report(output, 0),
            json!({"equal": true, "scope": ["summary", "connectivity", "pose_at"], "differences": []})
        );
    }
}

#[test]
fn different_topologies_return_exit_three_with_ordered_differences() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("left.obj"),
        format!("{OBJ_VERTICES}f 1 2 3\n"),
    )
    .unwrap();
    fs::write(
        dir.path().join("right.obj"),
        format!("{OBJ_VERTICES}l 1 2 3\n"),
    )
    .unwrap();

    let json = run(dir.path(), "left.obj", "right.obj", &["--json"]);
    assert_eq!(
        report(json, 3),
        json!({
            "equal": false,
            "scope": ["summary", "connectivity"],
            "differences": [
                {"path": "meshes[0].primitives[0].topology", "left": "Triangles", "right": "Lines"},
                {"path": "meshes[0].primitives[0].face_count", "left": 1, "right": 2}
            ]
        })
    );
}

#[test]
fn material_variants_compare_names_and_bindings_independently_of_mapping_order() {
    let dir = tempfile::tempdir().unwrap();
    let first = json!({"material": 0, "variants": [0]});
    let second = json!({"material": 1, "variants": [1]});
    let extension = "KHR_materials_variants";
    for (stem, name, mappings) in [
        ("left", "warm", json!([first, second])),
        ("reordered", "warm", json!([second, first])),
        ("renamed", "neutral", json!([first, second])),
        (
            "remapped",
            "warm",
            json!([{"material": 1, "variants": [0]}, {"material": 0, "variants": [1]}]),
        ),
    ] {
        write_indexed_triangle(dir.path(), stem, [0, 1, 2], false);
        let path = dir.path().join(format!("{stem}.gltf"));
        let mut gltf: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        gltf["materials"] = json!([{"name": "red"}, {"name": "blue"}]);
        gltf["extensionsUsed"] = json!([extension]);
        gltf["extensions"] = json!({(extension): {"variants": [{"name": name}, {"name": "cool"}]}});
        gltf["meshes"][0]["primitives"][0]["extensions"] =
            json!({(extension): {"mappings": mappings}});
        fs::write(path, gltf.to_string()).unwrap();
    }
    let compare = |other| run(dir.path(), "left.gltf", other, &["--json"]);
    assert_eq!(report(compare("reordered.gltf"), 0)["equal"], true);
    let renamed = report(compare("renamed.gltf"), 3);
    assert_eq!(
        renamed["differences"][0]["path"],
        "material_variants[0].name"
    );
    let remapped = report(compare("remapped.gltf"), 3);
    assert!(
        remapped["differences"][0]["path"]
            .as_str()
            .unwrap()
            .starts_with("meshes[0].primitives[0].material_variants")
    );
}

#[test]
fn diff_prints_both_inputs_diagnostics_before_a_fatal_import_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("left.obj"),
        format!("mtllib absent.mtl\n{OBJ_VERTICES}f 1 2 3\n"),
    )
    .unwrap();
    fs::write(
        dir.path().join("right.obj"),
        b"# \xff\nv 0 0 0\nv invalid\n",
    )
    .unwrap();
    let output = run(dir.path(), "left.obj", "right.obj", &["--json"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<_> = stderr.lines().collect();
    assert_eq!(lines.len(), 3, "{stderr}");
    assert!(
        lines[0].starts_with("import: warning[obj.mtl_unavailable]"),
        "{stderr}"
    );
    assert!(
        lines[1].starts_with("import: warning[obj.invalid_utf8_replaced]"),
        "{stderr}"
    );
    assert!(lines[2].starts_with("error: import right.obj:"), "{stderr}");
}

#[test]
fn diff_compares_wide_bounds_before_outward_rounding() {
    let dir = tempfile::tempdir().unwrap();
    for (file, x) in [
        ("left.ply", 0.999_999_999_f64),
        ("right.ply", 1.000_000_001),
    ] {
        fs::write(dir.path().join(file), format!("ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n{x} 0 0\n")).unwrap();
    }
    let compare = |threshold| {
        run(
            dir.path(),
            "left.ply",
            "right.ply",
            &["--json", "--pose-at", "0", "--tolerance", threshold],
        )
    };
    assert_eq!(report(compare("1e-8"), 0)["equal"], true);
    let different = report(compare("0"), 3);
    for (index, expected) in ["bounds", "pose.bounds"].into_iter().enumerate() {
        let bound = &different["differences"][index];
        assert_eq!(bound["path"], expected);
        assert_eq!(bound["left"]["min"][0], 0.999_999_999);
        assert_eq!(bound["right"]["max"][0], 1.000_000_001);
    }
}

#[test]
fn diff_preserves_rigid_world_precision_when_position_morphs_are_inactive() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(16_777_216.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let node = scene.add_root_node(node);
    let primitive = Primitive::new(TopologyKind::Points, vec![[0.5_f32, 0.0, 0.0]].into());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.add_mesh_instance(node, mesh).unwrap();
    write_diff_scene(dir.path(), "rigid.glb", &scene);
    scene[mesh].morph_targets.push(MorphTargetInfo::default());
    scene[mesh].default_morph_weights.push(0.0);
    let mut deltas = MorphTargetDeltas::default();
    deltas.positions = Some(MorphDelta::Dense(vec![[4.0, 0.0, 0.0]]));
    scene[mesh].primitives[0].morph_deltas.push(deltas);
    write_diff_scene(dir.path(), "zero.glb", &scene);
    scene[mesh].default_morph_weights[0] = 1.0;
    write_diff_scene(dir.path(), "active.glb", &scene);
    scene[mesh].primitives[0].morph_deltas[0].positions = Some(MorphDelta::Dense(vec![[0.0; 3]]));
    write_diff_scene(dir.path(), "zero-displacement.glb", &scene);

    let compare = |other| {
        run(
            dir.path(),
            "rigid.glb",
            other,
            &["--json", "--pose-at", "0", "--tolerance", "0"],
        )
    };
    assert_eq!(report(compare("zero.glb"), 0)["equal"], true);
    assert_eq!(report(compare("zero-displacement.glb"), 0)["equal"], true);
    let different = report(compare("active.glb"), 3);
    assert_eq!(different["differences"][0]["path"], "pose.bounds");
}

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

fn write_diff_scene(dir: &Path, name: &str, scene: &Scene) {
    Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_file(dir.join(name), scene)
        .unwrap();
}

#[test]
fn tolerance_applies_to_material_factors_and_animation_keys() {
    let dir = tempfile::tempdir().unwrap();
    write_animated_points(dir.path(), "left", 0.25, 0.5, 3.0);
    write_animated_points(dir.path(), "right", 0.25, 0.625, 3.125);

    for (tolerance, code) in [("0.0625", 3), ("0.125", 0)] {
        let json = run(
            dir.path(),
            "left.gltf",
            "right.gltf",
            &["--json", "--tolerance", tolerance],
        );
        let expected = if code == 3 {
            json!({
                "equal": false,
                "scope": ["summary", "connectivity"],
                "differences": [
                    {"path": "materials[0].pbr_metallic_roughness.metallic", "left": 0.5, "right": 0.625},
                    {"path": "animations[0].channels[0].values[1]", "left": [3.0, 1.0, 1.0], "right": [3.125, 1.0, 1.0]}
                ]
            })
        } else {
            json!({"equal": true, "scope": ["summary", "connectivity"], "differences": []})
        };
        assert_eq!(report(json, code), expected);
    }
}

#[test]
fn sampled_world_positions_use_absolute_tolerance_even_with_equal_bounds() {
    let dir = tempfile::tempdir().unwrap();
    write_animated_points(dir.path(), "left", 0.25, 0.5, 3.0);
    write_animated_points(dir.path(), "right", 0.375, 0.5, 3.0);

    // Only the interior point differs. The animated parent's X scale grows from 1 to 2
    // by the second sample time, doubling the distance between the world-space points.
    let compare = |time, tolerance| {
        run(
            dir.path(),
            "left.gltf",
            "right.gltf",
            &["--json", "--pose-at", time, "--tolerance", tolerance],
        )
    };
    let equal =
        json!({"equal": true, "scope": ["summary", "connectivity", "pose_at"], "differences": []});
    assert_eq!(report(compare("0", "0.125"), 0), equal);
    assert_eq!(report(compare("1", "0.25"), 0), equal);
    assert_eq!(
        report(compare("1", "0.125"), 3),
        json!({
            "equal": false,
            "scope": ["summary", "connectivity", "pose_at"],
            "differences": [{
                "path": "pose.mesh_instances[0].placements[0].primitives[0].positions[3]",
                "left": [2.5, 3.25, 0.0], "right": [2.75, 3.25, 0.0]
            }]
        })
    );
}

#[test]
fn sampled_pose_includes_vrm_node_constraints() {
    let dir = tempfile::tempdir().unwrap();
    for stem in ["left", "right"] {
        write_animated_points(dir.path(), stem, 0.25, 0.5, 2.0);
        let path = dir.path().join(format!("{stem}.gltf"));
        let mut gltf: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        // Draw the first three points as a visible triangle for the preview checks.
        gltf["meshes"][0]["primitives"][0]["mode"] = json!(4);
        gltf["accessors"][0]["count"] = json!(3);
        gltf["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"translation": [3, 3, 0]}));
        gltf["scenes"][0]["nodes"] = json!([0, 2]);
        if stem == "right" {
            gltf["extensionsUsed"] = json!(["VRMC_node_constraint"]);
            gltf["nodes"][1]["extensions"] = json!({
                "VRMC_node_constraint": {
                    "specVersion": "1.0",
                    "constraint": { "aim": {"source": 2, "aimAxis": "PositiveZ", "weight": 1} }
                }
            });
        }
        fs::write(path, gltf.to_string()).unwrap();
    }
    let structural = run(dir.path(), "left.gltf", "right.gltf", &["--json"]);
    assert_eq!(report(structural, 3)["differences"][0]["path"], "scene.vrm");
    let sampled = run(
        dir.path(),
        "left.gltf",
        "right.gltf",
        &["--json", "--pose-at", "0"],
    );
    let sampled = report(sampled, 3);
    let vertex = sampled["differences"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| {
            entry["path"] == "pose.mesh_instances[0].placements[0].primitives[0].positions[1]"
        })
        .expect("constrained world vertex differs");
    assert_coordinates(&vertex["left"], [3.0, 3.0, 0.0]);
    assert_coordinates(&vertex["right"], [2.0, 3.0, -1.0]);

    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let baked = cli(&[
        "convert",
        "right.gltf",
        "baked.glb",
        "--bake-frame",
        "0",
        "--bake-clip",
        "0",
        "--json",
    ]);
    assert!(baked.status.success(), "{baked:?}");
    let baked_scene = baozi::Importer::default()
        .read_file(dir.path().join("baked.glb"))
        .unwrap()
        .scene;
    let bounds = baked_scene.compute_bounds_f64().unwrap();
    assert_coordinates(&json!(bounds.0), [2.0, 3.0, -1.0]);
    assert_coordinates(&json!(bounds.1), [2.0, 4.0, 0.0]);

    for (asset, pose) in [
        ("right.gltf", &["--pose-at", "0"][..]),
        ("baked.glb", &[][..]),
    ] {
        let lint = report(cli(&[&["lint", asset, "--json"][..], pose].concat()), 0);
        assert_coordinates(&lint["metrics"]["bounds_min_meters"], [2.0, 3.0, -1.0]);
        assert_coordinates(&lint["metrics"]["bounds_max_meters"], [2.0, 4.0, 0.0]);
        let render = report(
            cli(&[
                &[
                    "render", asset, "pose.png", "--view", "iso", "--size", "64", "--json",
                ][..],
                pose,
            ]
            .concat()),
            0,
        );
        let coverage = &render["outputs"][0]["coverage"];
        assert_eq!(coverage["rendered_triangles"], 1);
        assert_coordinates(&coverage["bounds_min"], [2.0, 3.0, -1.0]);
        assert_coordinates(&coverage["bounds_max"], [2.0, 4.0, 0.0]);
    }
    let compared = run(
        dir.path(),
        "right.gltf",
        "baked.glb",
        &[
            "--visual-only",
            "--pose-at",
            "0",
            "--visual-mode",
            "clay",
            "--visual-size",
            "64",
            "--json",
        ],
    );
    assert_eq!(report(compared, 0)["visual"]["verdict"], "match");
}

fn assert_coordinates(value: &Value, expected: [f64; 3]) {
    let actual = value.as_array().expect("three coordinates");
    assert_eq!(actual.len(), 3);
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual.as_f64().unwrap() - expected).abs() < 1e-6,
            "{value} differs"
        );
    }
}

fn write_indexed_triangle(dir: &Path, stem: &str, indices: [u16; 3], reflected: bool) {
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

fn write_animated_points(dir: &Path, stem: &str, inner_x: f32, metallic: f32, end_scale: f32) {
    let positions = [
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, inner_x, 0.25, 0.0,
    ];
    let times = [0.0, 2.0];
    let scales = [1.0, 1.0, 1.0, end_scale, 1.0, 1.0];
    let data: Vec<u8> = positions
        .into_iter()
        .chain(times)
        .chain(scales)
        .flat_map(f32::to_le_bytes)
        .collect();
    let buffer = format!("{stem}.bin");
    fs::write(dir.join(&buffer), &data).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"translation": [2, 3, 0], "children": [1]}, {"mesh": 0}],
        "meshes": [{"primitives": [{"mode": 0, "attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"metallicFactor": metallic}}],
        "animations": [{
            "samplers": [{"input": 1, "output": 2}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "scale"}}]
        }],
        "buffers": [{"uri": buffer, "byteLength": data.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 8},
            {"buffer": 0, "byteOffset": 56, "byteLength": 24}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [2]},
            {"bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3"}
        ]
    });
    fs::write(dir.join(format!("{stem}.gltf")), gltf.to_string()).unwrap();
}
