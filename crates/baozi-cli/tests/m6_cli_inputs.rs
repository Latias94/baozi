#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::recipe::compute_build_key;
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use serde_json::{Value, json};

#[track_caller]
fn run(dir: &Path, args: &[&str], flags: &[&str], status: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?} {flags:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output
}

fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn strict_presets_reach_importers_and_change_strict_build_keys() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    fs::write(
        dir.join("positions.bin"),
        positions.map(f32::to_le_bytes).as_flattened(),
    )
    .unwrap();
    let mut gltf = json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "rotation": [0, 0, 0, 0.994]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "buffers": [{"byteLength": 36, "uri": "positions.bin"}],
    });
    let asset = dir.join("scan.gltf");
    fs::write(&asset, gltf.to_string()).unwrap();
    fs::write(
        dir.join("part.bzi"),
        "bzi 1\npart = external_part(\"scan.gltf\")\nroot {source: part}\n",
    )
    .unwrap();

    let validate = ["validate", "scan.gltf", "--scene", "0", "--json"];
    let build = [
        "build",
        "part.bzi",
        "--out",
        "part.usdz",
        "--dry-run",
        "--json",
    ];
    let exact = ["--strict", "--gltf-strict-preset", "exact"];
    let khronos = ["--strict", "--gltf-strict-preset", "khronos-validator"];
    for command in [&validate[..], &build[..]] {
        let missing = run(dir, command, &["--gltf-strict-preset", "exact"], 2);
        assert!(String::from_utf8_lossy(&missing.stderr).contains("--strict"));
        run(dir, command, &["--strict"], 0);
        run(dir, command, &khronos, 0);
        let rejected = run(dir, command, &exact, 1);
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("unit quaternion"));
    }

    gltf["nodes"][0]["rotation"][3] = json!(1.0);
    fs::write(&asset, gltf.to_string()).unwrap();
    let default = report(&run(dir, &build, &["--strict"], 0));
    let khronos = report(&run(dir, &build, &khronos, 0));
    let exact = report(&run(dir, &build, &exact, 0));
    assert_eq!(default["build_key"], khronos["build_key"]);
    assert_ne!(exact["build_key"], khronos["build_key"]);
    assert_eq!(exact["recipe_digest"], khronos["recipe_digest"]);
}

#[test]
fn detects_bom_prefixed_json_and_text_without_changing_the_legacy_build_key() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let json = json!({
        "schema_version": 1,
        "defs": {"body": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"source": "body"}],
    });
    fs::write(dir.join("legacy.bzi"), format!("\u{feff}\r\n  {json}")).unwrap();
    fs::write(
        dir.join("text.json"),
        "\u{feff}# box\nbzi 1\nbody = box(1m, 1m, 1m)\nroot {source: body}\n",
    )
    .unwrap();
    let build = ["build", "--out", "body.glb", "--dry-run", "--json"];
    let legacy = report(&run(&dir, &build, &["legacy.bzi"], 0));
    let text = report(&run(&dir, &build, &["text.json"], 0));
    assert_eq!(text["recipe_digest"], legacy["recipe_digest"]);
    assert_eq!(text["build_key"], legacy["build_key"]);
    assert!(legacy.get("cleanup").is_none() && text.get("cleanup").is_none());
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(json.to_string().as_bytes(), &budget).unwrap();
    let compiled = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions {
            validate_f32_export_precision: true,
            ..CompileOptions::default()
        },
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    let delivery = r#"{"format":"glb","normal_handedness":"opengl","strict":false,"target":null}"#;
    assert_eq!(
        legacy["build_key"],
        compute_build_key(&compiled.build_key, &Default::default(), delivery)
    );
    let apply = [
        "apply",
        "--init",
        "--session",
        "work",
        "--dry-run",
        "--json",
    ];
    for filename in ["legacy.bzi", "text.json"] {
        let applied = report(&run(&dir, &apply, &[filename], 0));
        assert!(applied["gate_failures"].as_array().unwrap().is_empty());
        assert!(!dir.join("work").exists());
    }
}

#[test]
fn bounds_recipe_reads_and_reports_original_bzi_locations() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let max = ModelBudget::default().max_recipe_bytes;
    let huge = fs::File::create(dir.join("huge.bzi")).unwrap();
    huge.set_len((max + 1) as u64).unwrap();
    let build = ["build", "--out", "body.glb", "--dry-run", "--json"];
    let apply = [
        "apply",
        "--init",
        "--session",
        "work",
        "--dry-run",
        "--json",
    ];
    let built = report(&run(&dir, &build, &["huge.bzi"], 1));
    let applied = report(&run(&dir, &apply, &["huge.bzi"], 1));
    let limit = format!("{max} byte limit");
    assert!(
        built["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains(&limit)
    );
    assert_eq!(applied["error_kind"], "budget_exceeded");
    assert!(applied["message"].as_str().unwrap().contains(&limit));

    let source = "\u{feff}# décor\r\nbzi 1\r\nbody = box(1m, @, 1m)\r\n";
    fs::write(dir.join("bad.bzi"), source).unwrap();
    let built = report(&run(&dir, &build, &["bad.bzi"], 1));
    let at = source.find('@').unwrap();
    assert_eq!(
        built["diagnostics"][0]["location"],
        json!({
            "path": "bad.bzi", "line": 3, "column": 16, "byte_span": [at, at + 1],
        })
    );
    let applied = report(&run(&dir, &apply, &["bad.bzi"], 1));
    assert_eq!(applied["error_kind"], "invalid_recipe");
    assert!(
        applied["message"]
            .as_str()
            .unwrap()
            .contains("bad.bzi:3:16")
    );
    assert!(!dir.join("work").exists());
    assert!(!dir.join("body.glb").exists());
}
