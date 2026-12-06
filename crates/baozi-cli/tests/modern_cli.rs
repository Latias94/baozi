//! Exercise machine-readable reports and the global CLI and distribution flags.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::{Exporter, Importer, SceneSpace};
use serde_json::{Value, json};

const PARTIAL_OBJ: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0.5\nvn 0 0 1\n  f 1/1/1 2//1 3/1\n";
const TRIANGLE_OBJ: &str = "v 0 0 0\nv 2 0 0\nv 0 3 0\nf 1 2 3\n";
const GLTF_SPACE: &str = "right-handed, +Y up, +Z front, 1 m/unit, CCW, top-left UV";

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_baozi"));
    command.current_dir(dir).args(args);
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
}

fn report(output: &Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failure(output: &Output, code: i32, message: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message),
        "{output:?}"
    );
    assert!(!output.stderr.contains(&0x1b), "{output:?}");
}

#[test]
fn progress_stays_on_stderr_and_quiet_keeps_identical_json() {
    let dir = tempfile::tempdir().unwrap();
    for path in ["first.obj", "second.obj"] {
        fs::write(dir.path().join(path), TRIANGLE_OBJ).unwrap();
    }
    for args in [
        &["inspect", "first.obj", "--json"][..],
        &["validate", "first.obj", "--json"],
        &["validate", "first.obj", "second.obj", "--json"],
        &["diff", "first.obj", "second.obj", "--json"],
    ] {
        let baseline = run(dir.path(), args);
        assert!(report(&baseline).is_object());
        let mut progress_args = args.to_vec();
        progress_args.push("--progress");
        let progress = run(dir.path(), &progress_args);
        assert!(progress.status.success(), "{progress:?}");
        assert_eq!(progress.stdout, baseline.stdout);
        let stderr = String::from_utf8(progress.stderr).unwrap();
        assert!(stderr.contains("progress: import probe 0%"), "{stderr}");
        if args[0] == "validate" && args.len() == 4 {
            let first = stderr.find("[1/2] first.obj\n").unwrap();
            let second = stderr.find("[2/2] second.obj\n").unwrap();
            assert!(first < second);
        }
        if args[0] == "diff" {
            assert!(stderr.contains("progress: diff compare"), "{stderr}");
        }
        progress_args.push("--quiet");
        let quiet = run(dir.path(), &progress_args);
        assert_eq!(report(&quiet), report(&baseline));
        assert_eq!(quiet.stdout, baseline.stdout);
    }
}

fn write_tree_scene(dir: &Path) {
    let geometry: Vec<_> = [0.0f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 3.0, 0.0]
        .into_iter()
        .chain([0.0; 6])
        .flat_map(f32::to_le_bytes)
        .collect();
    fs::write(dir.join("tree.bin"), geometry).unwrap();
    let primitives = json!({"attributes": {"POSITION": 0}});
    let scene = json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_node_visibility", "KHR_lights_punctual", "EXT_mesh_gpu_instancing"],
        "extensions": {"KHR_lights_punctual": {"lights": [{"name": "Key", "type": "point"}]}},
        "scene": 0,
        "scenes": [{"name": "Tree", "nodes": [0, 3]}],
        "nodes": [
            {"name": "Hidden parent", "children": [1, 2],
             "extensions": {"KHR_node_visibility": {"visible": false}}},
            {"mesh": 0, "camera": 0,
             "extensions": {"EXT_mesh_gpu_instancing": {"attributes": {"TRANSLATION": 1}}}},
            {"name": "Light", "extensions": {"KHR_lights_punctual": {"light": 0}}},
            {"name": "Visible", "mesh": 0}
        ],
        "cameras": [{"name": "View", "type": "perspective", "perspective": {"yfov": 1, "znear": 0.1}}],
        "meshes": [{"name": "Panel", "primitives": [primitives, primitives]}],
        "buffers": [{"byteLength": 60, "uri": "tree.bin"}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [2, 3, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3"}
        ]
    });
    fs::write(dir.join("tree.gltf"), scene.to_string()).unwrap();
}

#[test]
fn inspect_tree_keeps_the_default_json_bytes_and_shows_scene_attachments() {
    let dir = tempfile::tempdir().unwrap();
    write_tree_scene(dir.path());
    let default = run(dir.path(), &["inspect", "tree.gltf", "--json"]);
    let expected = json!({
        "format": "gltf",
        "name": "Tree",
        "scene_space": SceneSpace::GLTF,
        "bounds": {"min": [0.0, 0.0, 0.0], "max": [2.0, 3.0, 0.0]},
        "counts": {
            "nodes": 4, "meshes": 1, "primitives": 2, "vertices": 6, "triangles": 2,
            "materials": 0, "images": 0, "skins": 0, "animations": 0, "variants": 0
        },
        "diagnostics": []
    });
    assert_eq!(report(&default), expected);
    assert_eq!(
        default.stdout,
        format!("{}\n", serde_json::to_string_pretty(&expected).unwrap()).as_bytes()
    );

    let text = run(dir.path(), &["inspect", "tree.gltf", "--tree"]);
    assert!(text.status.success() && text.stderr.is_empty(), "{text:?}");
    let text = std::str::from_utf8(&text.stdout).unwrap();
    assert!(
        text.contains(&format!("Scene space: {GLTF_SPACE}\n")),
        "{text}"
    );
    assert!(
        text.contains("Bounds: [0, 0, 0] to [2, 3, 0] (size: [2, 3, 0])"),
        "{text}"
    );
    assert!(text.find("Counts:").unwrap() < text.find("Scene tree:").unwrap());
    for line in [
        "├── #0 Hidden parent [hidden]",
        "│   ├── #1 (unnamed) [hidden] | mesh #0 Panel (primitives: 2, triangles: 2, instances: 2) | camera #0 View",
        "│   └── #2 Light [hidden] | light #0 Key",
        "└── #3 Visible | mesh #0 Panel (primitives: 2, triangles: 2)",
    ] {
        assert!(text.lines().any(|actual| actual == line), "{text}");
    }

    let mut with_tree = report(&run(
        dir.path(),
        &["inspect", "tree.gltf", "--tree", "--json"],
    ));
    let tree = with_tree.as_object_mut().unwrap().remove("tree").unwrap();
    assert_eq!(with_tree, expected);
    assert_eq!(tree[0]["id"], 0);
    assert_eq!(tree[0]["name"], "Hidden parent");
    assert_eq!(tree[0]["visible"], false);
    assert_eq!(tree[0]["effective_visible"], false);
    assert_eq!(
        tree[0]["children"][0],
        json!({
            "id": 1, "name": null, "visible": true, "effective_visible": false,
            "mesh_instances": [{
                "id": 0, "mesh": 0, "name": "Panel", "primitives": 2, "triangles": 2,
                "skin": null, "instance_count": 2
            }],
            "cameras": [0], "lights": [], "children": []
        })
    );
    assert_eq!(tree[0]["children"][1]["lights"], json!([0]));
    assert_eq!(tree[1]["id"], 3);
    assert_eq!(tree[1]["effective_visible"], true);
}

#[test]
fn inspect_tree_reports_only_actual_depth_truncation() {
    let dir = tempfile::tempdir().unwrap();
    for levels in [60, 61] {
        let nodes: Vec<_> = (1..levels)
            .map(|child| json!({"children": [child]}))
            .chain([json!({})])
            .collect();
        let gltf = json!({
            "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": nodes,
        });
        fs::write(dir.path().join("deep.gltf"), gltf.to_string()).unwrap();
        let tree = report(&run(
            dir.path(),
            &["inspect", "--tree", "--json", "deep.gltf"],
        ));
        assert_eq!(tree["counts"]["nodes"], levels);
        assert_eq!(
            tree.get("tree_truncated"),
            (levels == 61).then_some(&Value::Bool(true))
        );
        let mut children = &tree["tree"];
        for id in 0..60 {
            let node = &children[0];
            assert_eq!(node["id"], id);
            children = &node["children"];
        }
        assert_eq!(children, &json!([]));
        let text = run(dir.path(), &["inspect", "--tree", "deep.gltf"]);
        assert!(text.status.success() && text.stderr.is_empty(), "{text:?}");
        assert_eq!(
            String::from_utf8_lossy(&text.stdout).contains("[tree truncated]"),
            levels == 61
        );
    }
}

#[test]
fn validates_json_with_the_same_diagnostics_as_inspect() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    let inspected = report(&run(dir.path(), &["inspect", "partial.obj", "--json"]));
    let validated = report(&run(dir.path(), &["validate", "partial.obj", "--json"]));
    assert_eq!(
        validated,
        json!({
            "valid": true,
            "path": "partial.obj",
            "format": "obj",
            "diagnostics": inspected["diagnostics"],
        })
    );
    assert_eq!(
        validated["diagnostics"][0]["code"],
        "obj.partial_texcoord_channel"
    );
    let plain = run(dir.path(), &["validate", "partial.obj"]);
    assert!(plain.status.success(), "{plain:?}");
    assert_eq!(plain.stdout, b"Valid asset partial.obj\n");
    assert!(
        plain
            .stderr
            .starts_with(b"import: warning[obj.partial_texcoord_channel]:")
    );
    for args in [
        &["validate", "partial.obj", "--json", "--strict"][..],
        &["validate", "missing.obj", "--json"],
    ] {
        let failed = run(dir.path(), args);
        failure(&failed, 1, "error: import ");
    }
}

#[test]
fn validates_multiple_inputs_in_order_and_reports_every_failure() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["first.obj", "second.obj"] {
        fs::write(dir.path().join(name), TRIANGLE_OBJ).unwrap();
    }
    let passing = ["validate", "first.obj", "second.obj"];
    let expected_stdout = b"Valid asset first.obj\nValid asset second.obj\n";
    let text = run(dir.path(), &passing);
    assert!(text.status.success() && text.stderr.is_empty(), "{text:?}");
    assert_eq!(text.stdout, expected_stdout);
    let passed_file = |path: &str| json!({"path": path, "valid": true, "format": "obj", "diagnostics": [], "error": null});
    let passing_json = run(dir.path(), &[passing.as_slice(), &["--json"]].concat());
    assert_eq!(
        report(&passing_json),
        json!({
            "valid": true, "total": 2, "passed": 2, "failed": 0,
            "files": [passed_file("first.obj"), passed_file("second.obj")]
        })
    );

    let mixed = [
        "validate",
        "first.obj",
        "missing.obj",
        "second.obj",
        "absent.obj",
    ];
    let text = run(dir.path(), &mixed);
    assert_eq!(text.status.code(), Some(1), "{text:?}");
    assert_eq!(text.stdout, expected_stdout);
    let stderr = std::str::from_utf8(&text.stderr).unwrap();
    let mut errors = stderr.lines();
    assert!(
        errors
            .next()
            .unwrap()
            .starts_with("error: import missing.obj:")
    );
    assert!(
        errors
            .next()
            .unwrap()
            .starts_with("error: import absent.obj:")
    );
    assert!(errors.next().is_none(), "{text:?}");

    let output = run(dir.path(), &[mixed.as_slice(), &["--json"]].concat());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let batch: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(batch["valid"], false);
    assert_eq!(batch["total"], 4);
    assert_eq!(batch["passed"], 2);
    assert_eq!(batch["failed"], 2);
    assert_eq!(batch["files"][0], passed_file("first.obj"));
    assert_eq!(batch["files"][2], passed_file("second.obj"));
    for (index, path) in [(1, "missing.obj"), (3, "absent.obj")] {
        let failed = &batch["files"][index];
        assert_eq!(failed["path"], path);
        assert_eq!(failed["valid"], false);
        assert_eq!(failed["format"], Value::Null);
        assert_eq!(failed["diagnostics"], json!([]));
        assert!(
            failed["error"]
                .as_str()
                .unwrap()
                .starts_with(&format!("import {path}:"))
        );
    }
    failure(&run(dir.path(), &["validate"]), 2, "<INPUT>");
}

#[test]
fn batch_json_keeps_diagnostics_when_a_file_fails_after_import() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    fs::write(
        dir.path().join("scene.gltf"),
        r#"{"asset":{"version":"2.0"},"scenes":[{}]}"#,
    )
    .unwrap();
    let output = run(
        dir.path(),
        &[
            "validate",
            "--scene",
            "0",
            "partial.obj",
            "scene.gltf",
            "--json",
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let batch: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(batch["files"][0]["valid"], false);
    assert_eq!(batch["files"][0]["format"], "obj");
    assert_eq!(
        batch["files"][0]["diagnostics"][0]["code"],
        "obj.partial_texcoord_channel"
    );
    assert_eq!(
        batch["files"][0]["error"],
        "validate partial.obj: --scene requires a glTF, GLB, or VRM input"
    );
    assert_eq!(batch["files"][1]["valid"], true);
}

#[test]
fn conversion_json_reports_processed_counts_and_stage_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    let inspect = report(&run(dir.path(), &["inspect", "partial.obj", "--json"]));
    let options = ["convert", "partial.obj", "out.glb", "--json"];
    let converted = report(&run(dir.path(), &options));
    let export_warnings = converted["diagnostics"]["export"].as_array().unwrap();
    assert!(!export_warnings.is_empty(), "{converted:#}");
    for warning in export_warnings {
        assert_eq!(warning["severity"], "warning");
        assert!(warning["code"].is_string());
        assert!(warning["message"].is_string());
        assert_eq!(warning["location"], Value::Null);
    }
    assert_eq!(
        converted,
        json!({
            "input": "partial.obj",
            "output": "out.glb",
            "input_format": "obj",
            "output_format": "gltf",
            "input_space": inspect["scene_space"],
            "output_space": SceneSpace::GLTF,
            "counts_before": inspect["counts"],
            "counts_after": inspect["counts"],
            "diagnostics": {
                "import": inspect["diagnostics"],
                "postprocess": [],
                "export": export_warnings,
            }
        })
    );
    assert!(dir.path().join("out.glb").is_file());

    let progress = run(dir.path(), &[options.as_slice(), &["--progress"]].concat());
    assert!(progress.status.success(), "{progress:?}");
    assert_eq!(
        progress.stdout,
        serde_json::to_vec_pretty(&converted)
            .unwrap()
            .into_iter()
            .chain(*b"\n")
            .collect::<Vec<_>>()
    );
    let lines = std::str::from_utf8(&progress.stderr).unwrap();
    assert!(lines.contains("progress: import "), "{lines}");
    assert!(lines.contains("progress: export "), "{lines}");
    assert!(
        lines.lines().all(|line| line.starts_with("progress: ")),
        "{lines}"
    );
    failure(
        &run(
            dir.path(),
            &["convert", "partial.obj", "bad.unknown", "--json"],
        ),
        1,
        "error: export bad.unknown",
    );
}

#[test]
fn dry_run_encodes_the_primary_and_sidecars_without_writing_them() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    let args = [
        "convert",
        "partial.obj",
        "out.gltf",
        "--gltf-buffer",
        "separate",
        "--center",
    ];
    let text = run(dir.path(), &[args.as_slice(), &["--dry-run"]].concat());
    assert!(text.status.success(), "{text:?}");
    assert!(text.stdout.starts_with(b"Dry run: would write out.gltf ("));
    assert!(text.stdout.ends_with(b"bytes, 1 sidecar(s))\n"));
    assert!(
        std::str::from_utf8(&text.stderr)
            .unwrap()
            .contains("export: warning[")
    );
    let quiet = run(
        dir.path(),
        &[args.as_slice(), &["--dry-run", "--quiet"]].concat(),
    );
    assert!(
        quiet.status.success() && quiet.stdout.is_empty() && quiet.stderr.is_empty(),
        "{quiet:?}"
    );

    let mut previewed = report(&run(
        dir.path(),
        &[args.as_slice(), &["--dry-run", "--json"]].concat(),
    ));
    assert_eq!(previewed["dry_run"], true);
    assert_eq!(previewed["sidecar_count"], 1);
    let preview_size = previewed["output_bytes"].as_u64().unwrap();
    failure(
        &run(
            dir.path(),
            &[
                args.as_slice(),
                &["--dry-run", "--json", "--loss-policy", "strict"],
            ]
            .concat(),
        ),
        1,
        "error: export out.gltf",
    );
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        1,
        "the input must be the only file"
    );

    let written = report(&run(dir.path(), &[args.as_slice(), &["--json"]].concat()));
    assert_eq!(
        preview_size,
        fs::metadata(dir.path().join("out.gltf")).unwrap().len()
    );
    assert!(dir.path().join("out.bin").is_file());
    for field in ["dry_run", "output_bytes", "sidecar_count"] {
        previewed.as_object_mut().unwrap().remove(field);
    }
    assert_eq!(previewed, written);
}

#[test]
fn conversion_threads_produce_byte_identical_glb() {
    let dir = tempfile::tempdir().unwrap();
    let triangles = 1_400;
    let positions: Vec<_> = (0..triangles)
        .flat_map(|triangle| {
            let base = triangle as f32;
            [base, 0.0, 0.0, base + 0.5, 0.0, 0.0, base, 1.0, 0.0]
        })
        .flat_map(f32::to_le_bytes)
        .collect();
    let byte_length = positions.len();
    fs::write(dir.path().join("positions.bin"), positions).unwrap();
    let primitive = json!({"attributes": {"POSITION": 0}});
    let input = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [primitive, primitive, primitive]}],
        "buffers": [{"byteLength": byte_length, "uri": "positions.bin"}],
        "bufferViews": [{"buffer": 0, "byteLength": byte_length}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": triangles * 3,
            "type": "VEC3", "min": [0, 0, 0], "max": [triangles as f32 - 0.5, 1, 0]}],
    });
    fs::write(dir.path().join("input.gltf"), input.to_string()).unwrap();
    for (threads, output) in [
        ("1", "serial.glb"),
        ("2", "parallel.glb"),
        ("0", "auto.glb"),
    ] {
        let converted = command(
            dir.path(),
            &[
                "convert",
                "input.gltf",
                output,
                "--preset",
                "fast",
                "--threads",
                threads,
            ],
        )
        .env("RAYON_NUM_THREADS", "2")
        .output()
        .unwrap();
        assert!(converted.status.success(), "{converted:?}");
    }
    let serial = fs::read(dir.path().join("serial.glb")).unwrap();
    for output in ["parallel.glb", "auto.glb"] {
        assert!(
            serial == fs::read(dir.path().join(output)).unwrap(),
            "{output} differed from serial.glb"
        );
    }
}

#[test]
fn force_alias_replaces_conflicting_sidecars() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("triangle.obj"), TRIANGLE_OBJ).unwrap();
    let buffer = dir.path().join("out.bin");
    fs::write(&buffer, b"previous buffer").unwrap();
    let args = [
        "convert",
        "triangle.obj",
        "out.gltf",
        "--gltf-buffer",
        "separate",
    ];
    failure(&run(dir.path(), &args), 1, "error: export out.gltf");
    let dry = run(
        dir.path(),
        &[args.as_slice(), &["-f", "--dry-run"]].concat(),
    );
    assert!(dry.status.success(), "{dry:?}");
    assert_eq!(fs::read(&buffer).unwrap(), b"previous buffer");
    assert!(!dir.path().join("out.gltf").exists());

    let forced = run(dir.path(), &[args.as_slice(), &["-f"]].concat());
    assert!(forced.status.success(), "{forced:?}");
    assert_ne!(fs::read(buffer).unwrap(), b"previous buffer");
    assert!(dir.path().join("out.gltf").is_file());
}

#[test]
fn quiet_suppresses_text_but_keeps_json_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    for args in [
        &["-q", "inspect", "partial.obj"][..],
        &["validate", "partial.obj", "--quiet"],
        &[
            "convert",
            "partial.obj",
            "quiet.glb",
            "--quiet",
            "--progress",
        ],
    ] {
        let quiet = run(dir.path(), args);
        assert!(quiet.status.success(), "{quiet:?}");
        assert!(
            quiet.stdout.is_empty() && quiet.stderr.is_empty(),
            "{quiet:?}"
        );
    }
    assert!(dir.path().join("quiet.glb").is_file());
    let quiet_json = run(
        dir.path(),
        &["--quiet", "validate", "partial.obj", "--json"],
    );
    assert_eq!(
        report(&quiet_json)["diagnostics"][0]["code"],
        "obj.partial_texcoord_channel"
    );
    let failed = command(
        dir.path(),
        &["--color", "always", "validate", "--quiet", "absent.obj"],
    )
    .env("CLICOLOR_FORCE", "1")
    .output()
    .unwrap();
    failure(&failed, 1, "error: import absent.obj");
}

#[test]
fn color_never_inserts_ansi_on_pipes_or_in_json() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    let plain = run(dir.path(), &["--color", "never", "inspect", "partial.obj"]);
    let forced = command(dir.path(), &["inspect", "partial.obj", "--color", "always"])
        .env_remove("NO_COLOR")
        .env("CLICOLOR_FORCE", "1")
        .output()
        .unwrap();
    assert!(
        plain.status.success() && forced.status.success(),
        "{forced:?}"
    );
    assert_eq!(plain.stdout, forced.stdout);
    assert_eq!(plain.stderr, forced.stderr);
    assert!(!forced.stdout.contains(&0x1b) && !forced.stderr.contains(&0x1b));

    let json = command(
        dir.path(),
        &["--color", "always", "validate", "partial.obj", "--json"],
    )
    .env_remove("NO_COLOR")
    .env("CLICOLOR_FORCE", "1")
    .output()
    .unwrap();
    assert_eq!(report(&json)["valid"], true);
}

#[test]
fn selects_source_scene_and_rejects_it_for_other_importers() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("multi.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"name":"first"},{"name":"second"}]}"#,
    )
    .unwrap();
    assert_eq!(
        report(&run(
            dir.path(),
            &["inspect", "multi.gltf", "--scene", "1", "--json"]
        ))["name"],
        "second"
    );
    assert_eq!(
        report(&run(
            dir.path(),
            &["validate", "multi.gltf", "--scene", "1", "--json"]
        ))["valid"],
        true
    );
    let bad_index = run(
        dir.path(),
        &["validate", "multi.gltf", "--scene", "2", "--json"],
    );
    failure(&bad_index, 1, "error: import multi.gltf");

    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    for prefix in [
        &["inspect", "partial.obj"][..],
        &["validate", "partial.obj"],
        &["convert", "partial.obj", "out.glb"],
    ] {
        let args = [prefix, &["--scene", "0", "--json"]].concat();
        failure(
            &run(dir.path(), &args),
            1,
            "--scene requires a glTF, GLB, or VRM input",
        );
    }
}

#[test]
fn resource_limits_apply_to_all_imports_and_each_side_of_diff() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    fs::write(
        dir.path().join("small.gltf"),
        r#"{"asset":{"version":"2.0"}}"#,
    )
    .unwrap();
    for (flag, amount) in [
        ("--max-file-bytes", "45"),
        ("--max-total-bytes", "45"),
        ("--max-vertices", "2"),
        ("--max-indices", "2"),
        ("--max-meshes", "0"),
    ] {
        for prefix in [
            &["inspect", "partial.obj"][..],
            &["validate", "partial.obj"],
            &["diff", "small.gltf", "partial.obj"],
            &["diff", "partial.obj", "small.gltf"],
            &["convert", "partial.obj", "out.glb"],
        ] {
            let args = [prefix, &[flag, amount]].concat();
            failure(&run(dir.path(), &args), 1, "error: import partial.obj:");
        }
    }
}

#[test]
fn inspects_a_draco_compressed_gltf_fixture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let asset =
        root.join("tools/consumers/assets/fixtures/upstream/Models/Box/glTF-Draco/Box.gltf");
    let output = run(&root, &["inspect", "--json", asset.to_str().unwrap()]);
    let decoded = report(&output);
    assert_eq!(decoded["format"], "gltf");
    assert_eq!(decoded["counts"]["vertices"], 24);
    assert_eq!(decoded["counts"]["triangles"], 12);
    assert_eq!(decoded["bounds"]["min"], json!([-0.5, -0.5, -0.5]));
    assert_eq!(decoded["bounds"]["max"], json!([0.5, 0.5, 0.5]));
}

#[test]
fn formats_uses_the_runtime_registries_and_sorted_cli_values() {
    let dir = tempfile::tempdir().unwrap();
    let formatted = report(&run(dir.path(), &["formats", "--json"]));
    let import_records = Importer::default()
        .registry()
        .formats()
        .map(|format| (format.id, format.name, format.extensions))
        .collect();
    let export_records = Exporter::default()
        .registry()
        .formats()
        .map(|format| (format.id, format.name, format.extensions))
        .collect();
    assert_eq!(
        formatted,
        json!({
            "importers": sorted_formats(import_records),
            "exporters": sorted_formats(export_records),
            "presets": ["fast", "gpu", "max", "none", "quality", "web"],
            "spaces": ["blender", "directx", "gltf", "opengl", "unity", "unreal", "vulkan", "wgpu"],
            "targets": ["bevy", "godot", "unity", "unreal", "web"],
        })
    );
    let human = run(dir.path(), &["formats"]);
    assert!(human.status.success(), "{human:?}");
    let text = std::str::from_utf8(&human.stdout).unwrap();
    for heading in [
        "Import formats",
        "Export formats",
        "Presets:",
        "Spaces:",
        "Targets:",
    ] {
        assert!(text.contains(heading), "{text}");
    }
}

fn sorted_formats(mut records: Vec<(&str, &str, &[&str])>) -> Vec<Value> {
    records.sort_unstable_by_key(|record| record.0);
    records
        .into_iter()
        .map(|(id, name, extensions)| {
            let mut extensions = extensions.to_vec();
            extensions.sort_unstable();
            json!({"id": id, "name": name, "extensions": extensions})
        })
        .collect()
}

#[test]
fn generators_cover_all_shells_and_manual_pages() {
    let dir = tempfile::tempdir().unwrap();
    for (shell, signature) in [
        ("bash", "_baozi()"),
        ("zsh", "#compdef baozi"),
        ("fish", "__fish_baozi_global_optspecs"),
        ("powershell", "Register-ArgumentCompleter"),
        ("elvish", "set edit:completion:arg-completer[baozi]"),
    ] {
        let output = run(dir.path(), &["completions", shell, "--quiet"]);
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        let script = std::str::from_utf8(&output.stdout).unwrap();
        assert!(script.contains(signature), "{shell}: missing {signature}");
        for subcommand in [
            "build",
            "list-scenes",
            "formats",
            "lint",
            "render",
            "apply",
            "session",
            "mcp",
        ] {
            assert!(script.contains(subcommand), "{shell}: missing {subcommand}");
        }
    }

    let stdout = run(dir.path(), &["man"]);
    for folder in ["share/man1", "second"] {
        let output = run(dir.path(), &["man", "--out-dir", folder]);
        assert!(output.status.success(), "{output:?}");
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{output:?}"
        );
    }
    let pages = [
        "baozi-apply.1",
        "baozi-build.1",
        "baozi-checkout-recipe.1",
        "baozi-checkpoint.1",
        "baozi-completions.1",
        "baozi-convert.1",
        "baozi-describe.1",
        "baozi-diff.1",
        "baozi-formats.1",
        "baozi-inspect.1",
        "baozi-lint.1",
        "baozi-list-deps.1",
        "baozi-list-scenes.1",
        "baozi-man.1",
        "baozi-mcp.1",
        "baozi-render.1",
        "baozi-rollback.1",
        "baozi-session-build.1",
        "baozi-session-diff.1",
        "baozi-session-edit.1",
        "baozi-session-gc.1",
        "baozi-session-init.1",
        "baozi-session-inspect.1",
        "baozi-session-lint.1",
        "baozi-session-log.1",
        "baozi-session-materialize.1",
        "baozi-session-recover.1",
        "baozi-session-status.1",
        "baozi-session.1",
        "baozi-undo.1",
        "baozi-validate.1",
        "baozi.1",
    ];
    let folder = dir.path().join("share/man1");
    let mut written: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    written.sort_unstable();
    assert_eq!(written, pages);
    for page in pages {
        let generated = fs::read_to_string(folder.join(page)).unwrap();
        assert!(generated.contains(&format!(".TH {} 1", page.trim_end_matches(".1"))));
        let flags: &[&str] = match page {
            "baozi-render.1" => &["--pose-at", "--clip", "name:"],
            "baozi-lint.1" => &[
                "--clip",
                "name:",
                "--contact-tolerance",
                "--near-gap",
                "--warn-on-near-gap",
            ],
            "baozi-build.1" => &[
                "--clip",
                "name:",
                "--pose-at",
                "--contact-tolerance",
                "--near-gap",
                "--warn-on-near-gap",
                "--embed-mating-metadata",
            ],
            "baozi-diff.1" => &["--pose-at", "--clip", "name:"],
            "baozi-convert.1" => &["--bake-frame", "--bake-clip", "name:"],
            "baozi-session-build.1" => &[
                "--lint",
                "--pose-at",
                "--clip",
                "name:",
                "--bake-at",
                "--fail-on",
                "--strict",
                "--no-strict",
                "--check-contacts",
                "--contacts",
                "--contact-tolerance",
                "--near-gap",
                "--warn-on-near-gap",
                "--dry-run",
            ],
            "baozi-session-edit.1" => &[
                "--session",
                "--ops-file",
                "--expected-head",
                "--request-id",
                "--strict",
                "--no-strict",
            ],
            "baozi-apply.1" | "baozi-session-lint.1" => &["--strict", "--no-strict"],
            "baozi-mcp.1" => &["--session", "--read-only", "--max-message-bytes"],
            _ => &[],
        };
        let unescaped = generated.replace("\\-", "-");
        for flag in flags {
            assert!(unescaped.contains(flag), "{page}: missing {flag}");
        }
        let option_section = |flag: &str| {
            let heading = format!("\\fB{flag}\\fR");
            unescaped
                .split("\n.TP\n")
                .find(|section| section.starts_with(&heading))
                .unwrap_or_else(|| panic!("{page}: missing option section for {flag}"))
        };
        if matches!(page, "baozi-render.1" | "baozi-build.1") {
            let modes = option_section("--mode");
            assert!(modes.contains("Possible values:"), "{page}: {modes}");
            for mode in ["shaded", "contact"] {
                assert!(
                    modes.lines().any(|line| line == mode),
                    "{page}: missing mode {mode}"
                );
            }
        }
        if matches!(page, "baozi-lint.1" | "baozi-build.1") {
            let contacts = option_section("--check-contacts");
            assert!(
                contacts.contains("Audit physical contact, penetration, and clearance"),
                "{page}: {contacts}"
            );
        }
        assert_eq!(
            generated,
            fs::read_to_string(dir.path().join("second").join(page)).unwrap()
        );
    }
    assert!(
        stdout.status.success() && stdout.stderr.is_empty(),
        "{stdout:?}"
    );
    assert_eq!(stdout.stdout, fs::read(folder.join("baozi.1")).unwrap());
}
