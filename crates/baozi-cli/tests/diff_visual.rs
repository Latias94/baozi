use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::image_codec::encode_rgba8_png;
use serde_json::{Value, json};

const OBJ_VERTICES: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";
const TRIANGLE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
const GLTF_INPUTS: [&str; 2] = ["left/mesh.gltf", "right/mesh.gltf"];
const OBJ_INPUTS: [&str; 2] = ["left/mesh.obj", "right/mesh.obj"];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn diff(dir: &Path, inputs: [&str; 2], options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .arg("diff")
        .args(inputs)
        .arg("--json")
        .args(options)
        .output()
        .expect("baozi starts")
}

#[track_caller]
fn assert_exit(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[track_caller]
fn report(output: Output, code: i32) -> Value {
    assert_exit(&output, code);
    serde_json::from_slice(&output.stdout).expect("one JSON report")
}

#[track_caller]
fn assert_error(output: Output, code: i32) {
    assert_exit(&output, code);
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(!output.stderr.is_empty(), "{output:?}");
}

#[test]
fn legacy_json_matches_the_previous_output_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("triangle.obj"), TRIANGLE).unwrap();
    fs::write(dir.join("line.obj"), format!("{OBJ_VERTICES}l 1 2 3\n")).unwrap();

    let different = diff(dir, ["triangle.obj", "line.obj"], &[]);
    assert_exit(&different, 3);
    assert!(different.stderr.is_empty(), "{different:?}");
    assert_eq!(
        different.stdout,
        br#"{
  "differences": [
    {
      "left": "Triangles",
      "path": "meshes[0].primitives[0].topology",
      "right": "Lines"
    },
    {
      "left": 1,
      "path": "meshes[0].primitives[0].face_count",
      "right": 2
    }
  ],
  "equal": false,
  "scope": [
    "summary",
    "connectivity"
  ]
}
"#
    );

    let matched = diff(dir, ["triangle.obj"; 2], &["--pose-at", "0"]);
    assert_exit(&matched, 0);
    assert!(matched.stderr.is_empty(), "{matched:?}");
    assert_eq!(
        matched.stdout,
        br#"{
  "differences": [],
  "equal": true,
  "scope": [
    "summary",
    "connectivity",
    "pose_at"
  ]
}
"#
    );
}

#[test]
fn visual_flags_select_scope_and_use_sampled_geometry() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_textured_triangle(&dir.join("left"), RED, 0.0);
    write_textured_triangle(&dir.join("right"), RED, 3.0);
    let compare = |options: &[&str], code| report(diff(dir, GLTF_INPUTS, options), code);

    let combined = compare(&["--visual"], 3);
    assert_eq!(
        combined["scope"],
        json!(["summary", "connectivity", "visual"])
    );
    assert_eq!(combined["equal"], false);
    assert_eq!(combined["visual"]["verdict"], "match");
    assert_eq!(combined["visual"]["equal"], true);
    assert_eq!(
        combined["differences"][0]["path"],
        "animations[0].channels[0].values[1]"
    );

    let only = compare(&["--visual-only"], 0);
    assert_eq!(only["scope"], json!(["visual"]));
    assert_eq!(only["equal"], true);
    assert_eq!(only["differences"], json!([]));
    let visual = &only["visual"];
    assert_eq!(visual["schema_version"], 1);
    assert_eq!(visual["equal"], true);
    assert_eq!(visual["verdict"], "match");
    assert!(visual["coverage"].is_object(), "{visual}");
    assert!(visual["worst_panel"].is_object(), "{visual}");
    assert_eq!(visual["failure_reasons"], json!([]));
    assert_eq!(visual.get("output_path"), Some(&Value::Null));

    let combined = compare(&["--visual", "--pose-at", "1", "--clip", "0"], 3);
    assert_eq!(
        combined["scope"],
        json!(["summary", "connectivity", "pose_at", "visual"])
    );
    assert_eq!(combined["equal"], false);
    assert_eq!(combined["visual"]["verdict"], "different");
    assert!(
        combined["differences"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["path"]
                    .as_str()
                    .is_some_and(|path| path.starts_with("pose."))
            })
    );

    let only = compare(
        &["--visual-only", "--pose-at", "1", "--visual-mode", "clay"],
        3,
    );
    assert_eq!(only["scope"], json!(["visual", "pose_at"]));
    assert_eq!(only["equal"], false);
    assert_eq!(only["differences"], json!([]));
    assert_eq!(only["visual"]["verdict"], "different");
    assert_eq!(only["visual"]["equal"], false);
}

#[test]
fn visual_albedo_reports_texture_differences_and_inconclusive_appearance() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_textured_triangle(&dir.join("left"), RED, 0.0);
    write_textured_triangle(&dir.join("right"), BLUE, 0.0);

    let compared = report(diff(dir, GLTF_INPUTS, &["--visual"]), 3);
    assert_eq!(compared["differences"], json!([]));
    assert_eq!(compared["equal"], false);
    assert_eq!(compared["visual"]["verdict"], "different");
    assert_eq!(compared["visual"]["equal"], false);
    assert!(
        !compared["visual"]["failure_reasons"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    fs::remove_file(dir.join("right/albedo.png")).unwrap();
    let missing = report(diff(dir, GLTF_INPUTS, &["--visual-only"]), 3);
    assert_eq!(missing["visual"]["verdict"], "inconclusive");
    assert_eq!(
        missing["visual"]["coverage"]["right"]["missing_texture_faces"],
        1
    );
    assert_eq!(
        missing["visual"]["coverage"]["left"]["missing_texture_faces"],
        0
    );
    assert!(
        missing["visual"]["failure_reasons"]
            .as_array()
            .unwrap()
            .contains(&json!({"code": "uncomparable_appearance", "panel": null}))
    );

    write_texture(&dir.join("right"), RED);
    let path = dir.join(GLTF_INPUTS[1]);
    let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    document["materials"][0]["alphaMode"] = json!("BLEND");
    fs::write(path, document.to_string()).unwrap();
    let inconclusive = report(diff(dir, GLTF_INPUTS, &["--visual-only"]), 3);
    assert_eq!(inconclusive["equal"], false);
    assert_eq!(inconclusive["visual"]["verdict"], "inconclusive");
    assert_eq!(inconclusive["visual"]["equal"], false);
}

#[test]
fn human_output_distinguishes_inconclusive_visuals_from_structural_differences() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_textured_triangle(&dir.join("left"), RED, 0.0);
    write_textured_triangle(&dir.join("right"), RED, 3.0);
    fs::remove_file(dir.join("left/albedo.png")).unwrap();
    let human = |inputs: [&str; 2]| {
        let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(dir)
            .arg("diff")
            .args(inputs)
            .args(["--visual", "--visual-size", "32"])
            .output()
            .unwrap();
        assert_exit(&output, 3);
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(human([GLTF_INPUTS[0]; 2]).starts_with("Visual comparison inconclusive.\n"));
    assert!(human(GLTF_INPUTS).starts_with("Scenes differ.\n"));
}

#[test]
fn visual_heatmap_is_admitted_before_attempting_to_sample_a_clip() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_textured_triangle(&dir.join("left"), RED, 0.0);
    write_textured_triangle(&dir.join("right"), RED, 0.0);
    for mode in ["--visual-only", "--visual"] {
        let output = diff(
            dir,
            GLTF_INPUTS,
            &[
                mode,
                "--pose-at",
                "0",
                "--clip",
                "99",
                "--visual-size",
                "1024",
                "--visual-out",
                "diff.png",
            ],
        );
        assert_exit(&output, 1);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("visual heatmap width limit exceeded")
        );
        assert!(!dir.join("diff.png").exists());
    }
}

#[test]
fn visual_options_require_a_visual_diff_and_validate_size() {
    let dir = tempfile::tempdir().unwrap();
    for options in [
        &["--visual", "--visual-only"][..],
        &["--visual-mode", "albedo"],
        &["--visual-view", "quad"],
        &["--visual-size", "512"],
        &["--visual-profile", "strict"],
        &["--visual-out", "diff.png"],
        &["--visual", "--overwrite"],
        &["--visual", "--visual-size", "1"],
        &["--visual-only", "--visual-size", "2049"],
    ] {
        assert_error(diff(dir.path(), GLTF_INPUTS, options), 2);
    }
}

#[test]
fn visual_heatmaps_use_the_requested_layout_and_publish_without_clobbering() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("triangle.obj"), TRIANGLE).unwrap();
    let renders = dir.join("renders");
    fs::create_dir(&renders).unwrap();
    let path = renders.join("single.png");
    let sentinel = b"existing output";
    fs::write(&path, sentinel).unwrap();

    let compare = |options: &[&str]| diff(dir, ["triangle.obj"; 2], options);
    let single_options = [
        "--visual-only",
        "--visual-mode",
        "normals",
        "--visual-view",
        "back",
        "--visual-size",
        "37",
        "--visual-profile",
        "lossy",
        "--visual-out",
        "renders/single.png",
    ];
    assert_error(compare(&single_options), 1);
    assert_eq!(fs::read(&path).unwrap(), sentinel);
    assert_eq!(fs::read_dir(&renders).unwrap().count(), 1);

    #[cfg(unix)]
    let mut previous = fs::File::open(&path).unwrap();
    let single = report(
        compare(&[&single_options[..], &["--overwrite"]].concat()),
        0,
    );
    let visual = &single["visual"];
    assert_eq!(visual["mode"], "normals");
    assert_eq!(visual["profile"], "lossy");
    assert_eq!(visual["layout"], "single");
    assert_eq!(visual["panels"].as_array().unwrap().len(), 1);
    assert_eq!(visual["panels"][0]["view"], "back");
    assert_heatmap(dir, visual, &path, (111, 37));
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut bytes = Vec::new();
        previous.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, sentinel);
    }
    assert_eq!(fs::read_dir(&renders).unwrap().count(), 1);

    let quad = report(
        compare(&["--visual", "--visual-out", "renders/quad.png"]),
        0,
    );
    assert_eq!(quad["equal"], true);
    let visual = &quad["visual"];
    assert_eq!(visual["mode"], "albedo");
    assert_eq!(visual["profile"], "strict");
    assert_eq!(visual["layout"], "quad");
    assert_eq!(visual["panels"].as_array().unwrap().len(), 4);
    assert_heatmap(dir, visual, &renders.join("quad.png"), (1536, 512));

    let blocked = renders.join("blocked.png");
    fs::create_dir(&blocked).unwrap();
    assert_error(
        compare(&[
            "--visual",
            "--visual-size",
            "32",
            "--visual-out",
            "renders/blocked.png",
            "--overwrite",
        ]),
        1,
    );
    assert!(blocked.is_dir());
    assert_eq!(fs::read_dir(&blocked).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&renders).unwrap().count(), 3);
}

fn assert_heatmap(dir: &Path, visual: &Value, path: &Path, size: (u32, u32)) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }
    let reported_path = Path::new(
        visual["output_path"]
            .as_str()
            .expect("published output path"),
    );
    let reported = if reported_path.is_absolute() {
        reported_path.to_owned()
    } else {
        dir.join(reported_path)
    };
    assert_eq!(
        fs::canonicalize(reported).unwrap(),
        fs::canonicalize(path).unwrap()
    );
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(&bytes[12..16], b"IHDR");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), size);
}

#[test]
fn visual_output_protects_inputs_and_resolved_sidecars_on_both_sides() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for side in ["left", "right"] {
        let root = dir.join(side);
        write_textured_triangle(&root, RED, 0.0);
        fs::write(root.join("mesh.mtl"), "newmtl paint\nKd 1 1 1\n").unwrap();
        fs::write(
            root.join("mesh.obj"),
            format!("mtllib mesh.mtl\n{OBJ_VERTICES}usemtl paint\nf 1 2 3\n"),
        )
        .unwrap();
    }

    let reject = |inputs, out: &str| {
        assert_error(
            diff(
                dir,
                inputs,
                &[
                    "--visual-only",
                    "--visual-size",
                    "32",
                    "--visual-out",
                    out,
                    "--overwrite",
                ],
            ),
            1,
        );
    };
    for (inputs, filenames) in [
        (GLTF_INPUTS, &["mesh.gltf", "mesh.bin", "albedo.png"][..]),
        (OBJ_INPUTS, &["mesh.mtl"][..]),
    ] {
        report(
            diff(dir, inputs, &["--visual-only", "--visual-size", "32"]),
            0,
        );
        for side in ["left", "right"] {
            for filename in filenames {
                let relative = format!("{side}/{filename}");
                let path = dir.join(&relative);
                let original = fs::read(&path).unwrap();
                reject(inputs, &relative);
                assert_eq!(fs::read(&path).unwrap(), original, "{relative}");
                let alias = dir.join("hardlink.png");
                fs::hard_link(&path, &alias).unwrap();
                reject(inputs, "hardlink.png");
                assert_eq!(fs::read(&alias).unwrap(), original, "{relative}");
                assert_eq!(fs::read(&path).unwrap(), original, "{relative}");
                fs::remove_file(alias).unwrap();

                #[cfg(unix)]
                {
                    let alias = dir.join("symlink.png");
                    std::os::unix::fs::symlink(&path, &alias).unwrap();
                    reject(inputs, "symlink.png");
                    assert_eq!(fs::read_link(&alias).unwrap(), path, "{relative}");
                    assert_eq!(fs::read(&path).unwrap(), original, "{relative}");
                    fs::remove_file(alias).unwrap();
                }
            }
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let root = dir.join("right");
        let alias = dir.join("right-link");
        let original = fs::read(root.join("albedo.png")).unwrap();
        symlink(&root, &alias).unwrap();
        reject(GLTF_INPUTS, "right-link/albedo.png");
        assert_eq!(fs::read(root.join("albedo.png")).unwrap(), original);
        fs::remove_file(alias).unwrap();
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    for side in ["left", "right"] {
        assert_eq!(fs::read_dir(dir.join(side)).unwrap().count(), 5);
    }
}

#[test]
fn heatmap_does_not_create_directories_at_missing_sidecar_paths() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for side in ["left", "right"] {
        write_textured_triangle(&dir.join(side), RED, 0.0);
        fs::remove_file(dir.join(side).join("albedo.png")).unwrap();
    }
    for side in ["left", "right"] {
        let blocked = format!("{side}/albedo.png/nested/comparison.png");
        let output = diff(
            dir,
            GLTF_INPUTS,
            &[
                "--visual-only",
                "--visual-size",
                "32",
                "--visual-out",
                &blocked,
            ],
        );
        assert_exit(&output, 1);
        assert!(String::from_utf8_lossy(&output.stderr).contains("refusing to overwrite input"));
        assert!(!dir.join(side).join("albedo.png").exists());
    }
}

#[test]
fn generated_diff_man_page_lists_visual_options() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir.path())
        .args(["man", "--out-dir", "manual"])
        .output()
        .expect("baozi starts");
    assert_exit(&output, 0);
    let page = fs::read_to_string(dir.path().join("manual/baozi-diff.1")).unwrap();
    let page = page.replace("\\-", "-");
    for flag in [
        "--visual",
        "--visual-only",
        "--visual-mode",
        "--visual-view",
        "--visual-size",
        "--visual-profile",
        "--visual-out",
        "--overwrite",
    ] {
        assert!(page.contains(&format!(r"\fB{flag}\fR")), "missing {flag}");
    }
}

fn write_texture(dir: &Path, color: [u8; 4]) {
    fs::write(
        dir.join("albedo.png"),
        encode_rgba8_png(1, 1, &color).unwrap(),
    )
    .unwrap();
}

fn write_textured_triangle(dir: &Path, color: [u8; 4], end_x: f32) {
    fs::create_dir(dir).unwrap();
    write_texture(dir, color);
    let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let texcoords = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let times = [0.0, 1.0];
    let translations = [0.0, 0.0, 0.0, end_x, 0.0, 0.0];
    let buffer: Vec<_> = positions
        .into_iter()
        .chain(texcoords)
        .chain(times)
        .chain(translations)
        .flat_map(f32::to_le_bytes)
        .collect();
    fs::write(dir.join("mesh.bin"), &buffer).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}],
        "images": [{"uri": "albedo.png"}],
        "buffers": [{"uri": "mesh.bin", "byteLength": buffer.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 24},
            {"buffer": 0, "byteOffset": 60, "byteLength": 8},
            {"buffer": 0, "byteOffset": 68, "byteLength": 24}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
            {"bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3"}
        ],
        "animations": [{
            "samplers": [{"input": 2, "output": 3}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]
        }]
    });
    fs::write(dir.join("mesh.gltf"), gltf.to_string()).unwrap();
}
