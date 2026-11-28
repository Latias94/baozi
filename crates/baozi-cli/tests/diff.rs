use std::fs;
use std::path::Path;
use std::process::{Command, Output};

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
    assert_eq!(report(json, 0), json!({"equal": true, "differences": []}));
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
        assert_eq!(report(output, 0), json!({"equal": true, "differences": []}));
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
            "differences": [
                {"path": "meshes[0].primitives[0].topology", "left": "Triangles", "right": "Lines"},
                {"path": "meshes[0].primitives[0].face_count", "left": 1, "right": 2}
            ]
        })
    );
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
                "differences": [
                    {"path": "materials[0].pbr_metallic_roughness.metallic", "left": 0.5, "right": 0.625},
                    {"path": "animations[0].channels[0].values[1]", "left": [3.0, 1.0, 1.0], "right": [3.125, 1.0, 1.0]}
                ]
            })
        } else {
            json!({"equal": true, "differences": []})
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
    let equal = json!({"equal": true, "differences": []});
    assert_eq!(report(compare("0", "0.125"), 0), equal);
    assert_eq!(report(compare("1", "0.25"), 0), equal);
    assert_eq!(
        report(compare("1", "0.125"), 3),
        json!({
            "equal": false,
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
    let matching = run(dir.path(), "left.gltf", "right.gltf", &["--json"]);
    assert_eq!(report(matching, 0)["equal"], true);
    let sampled = run(
        dir.path(),
        "left.gltf",
        "right.gltf",
        &["--json", "--pose-at", "0"],
    );
    assert!(
        report(sampled, 3)["differences"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["path"]
                    .as_str()
                    .is_some_and(|path| path.starts_with("pose.") && path.contains("positions"))
            })
    );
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
