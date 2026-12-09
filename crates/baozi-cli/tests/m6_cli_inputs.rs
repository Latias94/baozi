#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::recipe::compute_build_key;
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi::model_cleanup::CLEANUP_ADAPTER_TAG;
use baozi::session::{
    BaoziSessionHost, EditOp, EditRequest, ExpectedHead, FsStore, ImportPolicyRecord, Session,
    SessionControl, SessionRequest,
};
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

    let validate = ["check", "scan.gltf", "--scene", "0", "--json"];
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
        "\u{feff}# box\nbzi 1\noption up_axis = +Y\nbody = box(1m, 1m, 1m)\nroot {source: body}\n",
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
        &CompileOptions::default().with_f32_export_precision_validation(true),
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
        "session",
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
        "session",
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
            "path": "bad.bzi", "line": 3, "column": 16,
            "byte_span": {"start": at, "end": at + 1},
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

#[test]
fn bzi_cli_params_apply_before_evaluation_in_build_and_apply() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    fs::write(
        dir.join("part.bzi"),
        "bzi 1\nparam d: float = 0.0\nparam n: int = 1\noverride n = 3\npart = box($(1 / d), $n, 1)\nroot {source: part}\n",
    )
    .unwrap();
    let built = report(&run(
        &dir,
        &[
            "build",
            "part.bzi",
            "--out",
            "part.glb",
            "--dry-run",
            "--json",
        ],
        &["--param", "d=2"],
        0,
    ));
    assert_eq!(built["resolved_params"], json!({"d": 2.0, "n": 3}));
    let applied = report(&run(
        &dir,
        &[
            "session",
            "apply",
            "part.bzi",
            "--init",
            "--session",
            "work",
            "--json",
        ],
        &["--param", "d=2"],
        0,
    ));
    assert_eq!(applied["committed"], true);
    run(
        &dir,
        &[
            "session",
            "checkout",
            "--session",
            "work",
            "--out",
            "resolved.json",
        ],
        &[],
        0,
    );
    let resolved: Value =
        serde_json::from_slice(&fs::read(dir.join("resolved.json")).unwrap()).unwrap();
    assert_eq!(resolved["defs"]["part"]["size"], json!([0.5, 3.0, 1.0]));
}

#[test]
fn first_bzi_apply_reports_compile_locations_and_loop_iterations() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let placement = "{source: part, attach: on_top}";
    let source =
        format!("bzi 1\npart = box(1,1,1)\nroots [\n  for i in 1..2 {{ {placement} }}\n]\n");
    fs::write(dir.join("bad.bzi"), &source).unwrap();
    let start = source.find(placement).unwrap();
    let column = source.lines().nth(3).unwrap().find(placement).unwrap() + 1;
    let build = ["build", "bad.bzi", "--out", "part.glb", "--json"];
    let built = report(&run(&dir, &build, &[], 1));
    assert_eq!(
        built["diagnostics"][0]["location"],
        json!({
            "path": "bad.bzi", "line": 4, "column": column,
            "byte_span": {"start": start, "end": start + placement.len()},
            "loop_iterations": [1],
        })
    );

    let apply = [
        "session",
        "apply",
        "bad.bzi",
        "--init",
        "--session",
        "work",
        "--json",
    ];
    let applied = report(&run(&dir, &apply, &[], 1));
    let failure = &applied["gate_failures"][0];
    assert_eq!(failure["code"], "invalid_recipe");
    let message = failure["message"].as_str().unwrap();
    assert!(
        message.starts_with(&format!("bad.bzi:4:{column}:")),
        "{message}"
    );
    assert!(message.contains("loop iterations [1]"), "{message}");
    assert_eq!(applied["head"]["commit_seq"], 0);
    assert!(!dir.join("part.glb").exists());
}

#[test]
fn first_bzi_apply_locates_conditioning_compile_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    fs::write(
        dir.join("bad.bzi"),
        "bzi 1\npart = box(1,1,1)\nclean = condition_external {source: part, steps: [weld_vertices {}]}\nroot {source: clean}\n",
    )
    .unwrap();
    let apply = [
        "session",
        "apply",
        "bad.bzi",
        "--init",
        "--session",
        "work",
        "--json",
    ];
    let applied = report(&run(&dir, &apply, &[], 1));
    let failure = &applied["gate_failures"][0];
    assert_eq!(failure["code"], "compile_failed");
    let message = failure["message"].as_str().unwrap();
    assert!(message.starts_with("bad.bzi:3:9:"), "{message}");
    assert!(message.contains("requires an external scene"), "{message}");
    assert_eq!(applied["head"]["commit_seq"], 0);
}

#[test]
fn m5_strict_cli_intents_replay_on_a_locked_baseline() {
    for apply in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        fs::write(
            dir.join("scan.ply"),
            "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
        )
        .unwrap();
        let recipe = json!({
            "schema_version": 1,
            "defs": {"scan": {"op":"external_part", "logical_ref":"scan.ply"}, "box": {"op":"box", "size":[1,1,1]}},
            "roots": [{"source":"scan"}],
        });
        let replace = || EditOp::ReplaceRecipe {
            recipe: serde_json::value::to_raw_value(&recipe).unwrap(),
            params: Default::default(),
            refresh_assets: false,
        };
        // The JSON reader used by M5 admitted this file under its 16 MiB limit.
        let padded = format!(
            "{}{recipe}",
            " ".repeat(ModelBudget::default().max_recipe_bytes)
        );
        fs::write(dir.join("recipe.json"), padded).unwrap();
        let session =
            Session::new(FsStore::init(dir.join("work")).unwrap()).with_host(BaoziSessionHost);
        let mut control = SessionControl::default();
        control.asset_root = Some(dir.clone());
        let mut base = EditRequest::new("base", ExpectedHead::ForceLatest, vec![replace()]);
        base.import_policy = Some({
            let mut import_policy_record = ImportPolicyRecord::default();
            import_policy_record.required_formats = vec!["ply".into()];
            import_policy_record
        });
        let base = session
            .execute(SessionRequest::Edit(base), &control)
            .unwrap();
        assert!(base.committed, "{:?}", base.gate_failures);

        let ops = if apply {
            vec![replace()]
        } else {
            vec![EditOp::PatchDefField {
                name: "box".into(),
                path: "size".into(),
                value: json!([2, 1, 1]),
            }]
        };
        // Record the original M5 CLI intent, whose policy is independent of the base lock.
        let mut m5 = EditRequest::new("m5", ExpectedHead::ForceLatest, ops);
        m5.import_policy = Some({
            let mut import_policy_record = ImportPolicyRecord::default();
            import_policy_record.strict = true;
            import_policy_record
        });
        m5.verify.strict = true;
        let original = session.execute(SessionRequest::Edit(m5), &control).unwrap();
        assert!(original.committed, "{:?}", original.gate_failures);

        let args = if apply {
            vec!["session", "apply", "recipe.json"]
        } else {
            vec!["session", "edit", "--set", "defs.box.size=[2,1,1]"]
        };
        let flags = [
            "--session",
            "work",
            "--json",
            "--strict",
            "--request-id",
            "m5",
        ];
        let replay = report(&run(&dir, &args, &flags, 0));
        assert_eq!(replay["replayed"], true);
        assert_eq!(replay["head"], json!(original.head));
        assert_eq!(replay["baseline_head"], json!(base.head));

        let with_preset = [flags.as_slice(), &["--gltf-strict-preset", "exact"]].concat();
        let conflict = report(&run(&dir, &args, &with_preset, 1));
        assert_eq!(conflict["error_kind"], "idempotency_conflict");
        let changed_intent = [flags.as_slice(), &["--message", "different"]].concat();
        let conflict = report(&run(&dir, &args, &changed_intent, 1));
        assert_eq!(conflict["error_kind"], "idempotency_conflict");
    }
}

#[test]
fn unplaced_cleanup_definitions_version_standalone_delivery_keys() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let recipe = json!({
        "schema_version": 1,
        "defs": {
            "raw": {"op":"external_part", "logical_ref":"unused.ply"},
            "clean": {"op":"condition_external", "source":"raw", "steps":[{"step":"weld_vertices"}]},
            "body": {"op":"box", "size":[1,1,1]},
        },
        "roots": [{"source":"body"}],
    });
    fs::write(dir.join("part.json"), recipe.to_string()).unwrap();
    fs::write(
        dir.join("part.bzi"),
        "bzi 1\noption up_axis = +Y\nraw = external_part(\"unused.ply\")\nclean = condition_external {source: raw, steps: [weld_vertices {}]}\nbody = box(1,1,1)\nroot {source: body}\n",
    )
    .unwrap();
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(recipe.to_string().as_bytes(), &budget).unwrap();
    let compiled = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default().with_f32_export_precision_validation(true),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    let delivery = json!({
        "format": "glb", "normal_handedness": "opengl", "strict": false, "target": null,
        "cleanup_adapter_version": CLEANUP_ADAPTER_TAG,
    });
    let expected = compute_build_key(
        &compiled.build_key,
        &Default::default(),
        &delivery.to_string(),
    );
    let build = ["build", "--out", "part.glb", "--dry-run", "--json"];
    for file in ["part.json", "part.bzi"] {
        let built = report(&run(&dir, &build, &[file], 0));
        assert_eq!(built["build_key"], expected);
        assert!(built.get("cleanup").is_none());
    }
}

#[test]
fn build_lint_checks_a_visible_delivery_warning_before_publishing() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    fs::write(
        dir.join("part.bzi"),
        "bzi 1\npart = box(1,1,1)\nroot {source: part, ground: true}\n",
    )
    .unwrap();
    let args = [
        "build", "part.bzi", "--out", "part.glb", "--target", "unity", "--lint", "--json",
    ];
    let failed = report(&run(&dir, &args, &["--fail-on", "warning"], 1));
    assert_eq!(failed["lint"]["passed"], false);
    assert!(
        failed["lint"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["code"] == "target.unity_gltf_profile" && finding["severity"] == "warning"
            })
    );
    assert!(!dir.join("part.glb").exists());
    run(&dir, &args, &["--fail-on", "error"], 0);
    assert!(dir.join("part.glb").is_file());
}
