#![forbid(unsafe_code)]

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

#[path = "support/m5_assets.rs"]
mod assets;
#[path = "support/m5_delivery_remediation.rs"]
mod delivery_remediation;
#[path = "support/m5_edit_remediation.rs"]
mod edit_remediation;
#[path = "support/m5_store_remediation.rs"]
mod store_remediation;

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_baozi"));
    command.current_dir(dir).args(args);
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().unwrap()
}

#[track_caller]
fn exit(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[track_caller]
fn json_output(output: &Output, expected: i32) -> Value {
    exit(output, expected);
    let parsed: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)));
    assert!(parsed.is_object(), "{parsed}");
    parsed
}

#[track_caller]
fn session(dir: &Path, args: &[&str], expected: i32) -> Value {
    json_output(
        &run(dir, &[args, &["--session", "work", "--json"]].concat()),
        expected,
    )
}

fn write_recipe(dir: &Path, name: &str, value: &Value) {
    fs::write(dir.join(name), serde_json::to_vec(value).unwrap()).unwrap();
}

fn block() -> Value {
    json!({
        "schema_version": 1,
        "defs": {"block": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"source": "block", "name": "body", "ground": true}]
    })
}

#[test]
fn apply_imports_recipe_v1_in_both_file_extensions() {
    for name in ["model.json", "model.bzi"] {
        let dir = tempfile::tempdir().unwrap();
        write_recipe(dir.path(), name, &block());
        let receipt = session(dir.path(), &["session", "apply", name, "--init"], 0);
        assert_eq!(receipt["head"]["commit_seq"], 1);
        assert_eq!(receipt["committed"], true);
        assert_eq!(
            session(dir.path(), &["session", "status"], 0)["head"],
            receipt["head"]
        );
    }
}

fn init(dir: &Path) -> Value {
    json_output(&run(dir, &["session", "init", "work", "--json"]), 0)
}

fn apply_box(dir: &Path, flags: &[&str]) -> Value {
    write_recipe(dir, "box.bzi", &block());
    session(
        dir,
        &[&["session", "apply", "box.bzi", "--init"][..], flags].concat(),
        0,
    )
}

fn expected(head: &Value) -> String {
    format!(
        "{}:{}:{}",
        head["store_instance_id"].as_str().unwrap(),
        head["commit_seq"],
        head["recipe_rev"].as_str().unwrap_or("none")
    )
}

#[test]
fn verifies_native_asset_lock_and_replays_without_the_source_assets() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let root = dir.join("source");
    fs::create_dir(&root).unwrap();
    let (gltf, bin) = assets::triangle();
    fs::write(root.join("mesh.gltf"), gltf).unwrap();
    fs::write(root.join("mesh.bin"), &bin).unwrap();
    write_recipe(dir, "asset.bzi", &assets::external_recipe());
    session(
        dir,
        &[
            "session",
            "apply",
            "asset.bzi",
            "--init",
            "--asset-root",
            "source",
        ],
        0,
    );
    session(
        dir,
        &[
            "session",
            "checkout",
            "--out",
            "checked-out.bzi",
            "--lock-out",
            "asset.lock",
        ],
        0,
    );
    let lock: Value = serde_json::from_slice(&fs::read(dir.join("asset.lock")).unwrap()).unwrap();
    let files = lock["assets"]["mesh.gltf"]["files"].as_object().unwrap();
    assert_eq!(
        files.keys().map(String::as_str).collect::<Vec<_>>(),
        ["mesh.bin", "mesh.gltf"]
    );

    let mut changed = bin.clone();
    changed[3] = 128; // Change the sign bit of a vertex coordinate without changing its geometry.
    fs::write(root.join("mesh.bin"), changed).unwrap();
    let apply = [
        "session",
        "apply",
        "asset.bzi",
        "--asset-root",
        "source",
        "--asset-lock",
        "asset.lock",
        "--request-id",
        "locked-import",
    ];
    let mismatch = session(dir, &apply, 1);
    assert_eq!(mismatch["error_kind"], "asset_lock_mismatch");
    assert_eq!(mismatch["head"]["commit_seq"], 1);

    fs::write(root.join("mesh.bin"), bin).unwrap();
    let committed = session(dir, &apply, 0);
    assert_eq!(committed["head"]["commit_seq"], 2);
    fs::remove_dir_all(root).unwrap();
    let replay = session(dir, &apply, 0);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["head"], committed["head"]);
    let built = session(dir, &["session", "build", "--out", "from-cas.glb"], 0);
    assert_eq!(built["build_key"], committed["build_key"]);
    assert!(
        fs::read(dir.join("from-cas.glb"))
            .unwrap()
            .starts_with(b"glTF")
    );
}

#[test]
fn patches_typed_fields_and_checks_out_an_attached_template() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let mut recipe = block();
    recipe["params"] = json!({"width": {"type": "float", "default": 1}});
    recipe["defs"]["block"]["size"][0] = json!({"$param": "width"});
    recipe["defs"]["radial"] = json!({"op": "array_radial", "source": "block", "count": 2, "axis": [0, 1, 0], "angle_deg": 45});
    write_recipe(dir, "template.bzi", &recipe);
    session(
        dir,
        &[
            "session",
            "apply",
            "template.bzi",
            "--init",
            "--param",
            "width=1.5",
        ],
        0,
    );
    let before = session(dir, &["session", "edit", "--set", "param.width=2.5"], 0);
    session(
        dir,
        &[
            "session",
            "checkout",
            "--out",
            "template-export.json",
            "--template",
        ],
        0,
    );
    let exported: Value =
        serde_json::from_slice(&fs::read(dir.join("template-export.json")).unwrap()).unwrap();
    assert_eq!(exported["template_json"], recipe);
    assert_eq!(exported["param_overrides"]["width"], 2.5);

    let invalid = session(
        dir,
        &["session", "edit", "--set", "defs.radial.angle_deg=90mm"],
        1,
    );
    assert_eq!(invalid["head"], before["head"]);
    assert_eq!(invalid["error_kind"], "invalid_request");
    let edited = session(
        dir,
        &[
            "session",
            "edit",
            "--set",
            "defs.block./size/0=125cm",
            "--set",
            "defs.block.size.1=750mm",
            "--set",
            "defs.block./size/2=25in",
            "--set",
            "defs.radial.angle_deg=90",
        ],
        0,
    );
    assert_eq!(edited["changed_parts"]["template_changed"], true);
    let inspected = session(dir, &["session", "inspect", "--part", "block"], 0);
    let size = inspected["data"]["definition"]["size"].as_array().unwrap();
    assert_eq!(size[..2], [json!(1.25), json!(0.75)]);
    assert!((size[2].as_f64().unwrap() - 0.635).abs() < f64::EPSILON);
    let detached = session(
        dir,
        &[
            "session",
            "checkout",
            "--out",
            "detached.json",
            "--template",
        ],
        1,
    );
    assert_eq!(detached["error_kind"], "template_detached");
    assert!(!dir.join("detached.json").exists());
}

fn edit_stdin(dir: &Path, bytes: &[u8], code: i32) -> Value {
    let mut child = command(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--ops-file",
            "-",
            "--json",
        ],
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    json_output(&child.wait_with_output().unwrap(), code)
}

#[test]
fn stdin_edit_preserves_raw_recipe_and_rejects_duplicate_keys() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    init(dir);
    let body = serde_json::to_string(&block()).unwrap();
    let request = format!(r#"[{{"op":"replace_recipe","recipe":{body}}}]"#);
    let applied = edit_stdin(dir, request.as_bytes(), 0);
    assert_eq!(applied["committed"], true);
    let duplicate = body.replacen("\"size\":", "\"size\":[2,2,2],\"size\":", 1);
    let request = format!(r#"[{{"op":"replace_recipe","recipe":{duplicate}}}]"#);
    let rejected = edit_stdin(dir, request.as_bytes(), 1);
    assert_eq!(rejected["committed"], false);
    assert_eq!(rejected["head"], applied["head"]);
    assert_eq!(rejected["gate_failures"][0]["code"], "invalid_recipe");
}

#[test]
fn history_is_monotonic_with_checkpoint_undo_rollback_and_aba() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let genesis = init(dir);
    let generation = genesis["head"]["store_instance_id"].as_str().unwrap();
    let a = apply_box(dir, &["--expected-head", &format!("{generation}:0")]);
    let b = session(
        dir,
        &["session", "edit", "--set", "defs.block./size/0=2m"],
        0,
    );
    let checkpoint = session(
        dir,
        &[
            "session",
            "checkpoint",
            "middle",
            "--note",
            "Keep the wide block",
        ],
        0,
    );
    assert_eq!(checkpoint["head"]["commit_seq"], 3);
    let listed = session(dir, &["session", "checkpoint", "--list"], 0);
    assert_eq!(
        listed["data"]["checkpoints"]["middle"]["note"],
        "Keep the wide block"
    );
    session(
        dir,
        &["session", "edit", "--set", "defs.block./size/0=3m"],
        0,
    );
    for (sequence, target) in [(5, &b), (6, &a), (7, &genesis)] {
        let undone = session(dir, &["session", "undo"], 0);
        assert_eq!(undone["head"]["commit_seq"], sequence);
        assert_eq!(undone["head"]["recipe_rev"], target["head"]["recipe_rev"]);
    }
    let rollback = session(dir, &["session", "rollback", "--checkpoint", "middle"], 0);
    assert_eq!(rollback["head"]["commit_seq"], 8);
    assert_eq!(rollback["head"]["recipe_rev"], b["head"]["recipe_rev"]);
    let stale = session(
        dir,
        &["session", "undo", "--expected-head", &expected(&b["head"])],
        1,
    );
    assert_eq!(stale["code"], "head_conflict");
    assert_eq!(stale["head"], rollback["head"]);

    let page = session(dir, &["session", "log", "--limit", "2"], 0);
    assert_eq!(page["data"]["next_before"], 7);
    let next = session(dir, &["session", "log", "--limit", "1", "--cursor", "7"], 0);
    assert_eq!(next["data"]["commits"][0]["commit_seq"], 6);
    let restored = session(dir, &["session", "rollback", "--commit", "1"], 0);
    assert_eq!(restored["head"]["recipe_rev"], a["head"]["recipe_rev"]);
    let deleted = session(dir, &["session", "checkpoint", "--delete", "middle"], 0);
    assert_eq!(deleted["head"]["commit_seq"], 10);
    assert_eq!(
        session(dir, &["session", "checkpoint", "--list"], 0)["data"]["checkpoints"],
        json!({})
    );
}

#[test]
fn idempotency_replays_before_cas_and_generation_rotation_breaks_old_preconditions() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let first = apply_box(dir, &[]);
    let baseline = expected(&first["head"]);
    let edit = [
        "session",
        "edit",
        "--ops-json",
        r#"[{"op":"set_name","name":"Second"}]"#,
        "--request-id",
        "new-name",
        "--expected-head",
        &baseline,
    ];
    let second = session(dir, &edit, 0);
    let third = session(dir, &["session", "undo"], 0);
    let replay = session(dir, &edit, 0);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["head"], second["head"]);
    assert_eq!(replay["current_head"], third["head"]);
    let mut different = edit;
    different[3] = r#"[{"op":"set_name","name":"Other"}]"#;
    let rejected = session(dir, &different, 1);
    assert_eq!(rejected["code"], "idempotency_conflict");
    assert_eq!(rejected["head"], third["head"]);

    let rotated = session(dir, &["session", "recover", "--recreate"], 0);
    assert_eq!(rotated["recreated"], true);
    assert_eq!(rotated["head"]["commit_seq"], 3);
    assert_ne!(
        rotated["head"]["store_instance_id"],
        third["head"]["store_instance_id"]
    );
    let stale = session(dir, &edit, 1);
    assert_eq!(stale["code"], "store_instance_mismatch");
    assert_eq!(stale["head"], rotated["head"]);
    session(dir, &["session", "gc"], 0);
}

#[test]
fn audits_compares_builds_and_materializes_retained_outputs() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let applied = apply_box(dir, &["--out", "original.glb", "--no-strict"]);
    let checked = session(
        dir,
        &[
            "session",
            "inspect",
            "--contacts",
            "--tree",
            "--topology",
            "--sockets",
        ],
        0,
    );
    for field in ["contacts", "tree", "topology", "sockets"] {
        assert!(
            !checked["data"][field].is_null(),
            "missing {field}: {checked}"
        );
    }
    let audit = session(
        dir,
        &[
            "session",
            "lint",
            "--target",
            "bevy",
            "--for-export",
            "glb",
            "--check-contacts",
            "--no-strict",
        ],
        0,
    );
    assert_eq!(audit["data"]["lint"]["evaluated_triangles"], 12);
    assert_eq!(audit["gate_failures"], json!([]));
    session(
        dir,
        &["session", "edit", "--set", "defs.block./size/0=2m"],
        0,
    );
    let diff = session(
        dir,
        &[
            "session",
            "diff",
            "--from",
            "1",
            "--to",
            "head",
            "--scene",
            "--visual",
            "--visual-size",
            "64",
            "--visual-out",
            "diff.png",
        ],
        3,
    );
    assert_eq!(diff["data"]["scene"]["equal"], false);
    assert_eq!(diff["data"]["visual"]["equal"], false);
    assert!(
        fs::read(dir.join("diff.png"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );
    session(dir, &["session", "diff", "--from", "head", "--to", "2"], 0);

    let build = session(
        dir,
        &[
            "session",
            "build",
            "--at",
            "1",
            "--out",
            "models/block.obj",
            "--render",
            "preview.png",
            "--layout",
            "single",
            "--size",
            "64",
        ],
        0,
    );
    assert_eq!(build["committed"], false);
    let obj = fs::read_to_string(dir.join("models/block.obj")).unwrap();
    let sidecar = obj
        .lines()
        .find_map(|line| line.strip_prefix("mtllib "))
        .unwrap();
    assert!(dir.join("models").join(sidecar).is_file(), "{obj}");
    assert!(
        fs::read(dir.join("preview.png"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );

    let id = applied["artifacts"][0]["artifact_id"].as_str().unwrap();
    session(
        dir,
        &["session", "materialize", "--at", "1", "--all-to", "all"],
        0,
    );
    session(
        dir,
        &[
            "session",
            "materialize",
            "--at",
            "1",
            "--artifact",
            id,
            "--out",
            "renamed.glb",
        ],
        0,
    );
    let original = fs::read(dir.join("original.glb")).unwrap();
    assert_eq!(fs::read(dir.join("all/original.glb")).unwrap(), original);
    assert_eq!(fs::read(dir.join("renamed.glb")).unwrap(), original);
    let protected = session(
        dir,
        &[
            "session",
            "materialize",
            "--artifact",
            id,
            "--out",
            "work/HEAD",
            "--overwrite",
        ],
        1,
    );
    assert_eq!(protected["code"], "path_excluded");
}

#[test]
fn dry_run_leaves_the_real_store_and_outputs_unmodified() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let preview = apply_box(dir, &["--out", "plan.glb", "--dry-run", "--no-strict"]);
    assert_eq!(preview["committed"], false);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(
        preview["data"]["planned_artifacts"][0]["filename"],
        "plan.glb"
    );
    assert!(!dir.join("work").exists());
    assert!(!dir.join("plan.glb").exists());
    let apply = apply_box(dir, &[]);
    let before = fs::read(dir.join("work/HEAD")).unwrap();
    let edit = session(
        dir,
        &[
            "session",
            "edit",
            "--set",
            "defs.block./size/0=5m",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(edit["head"], apply["head"]);
    assert_eq!(edit["committed"], false);
    assert_eq!(fs::read(dir.join("work/HEAD")).unwrap(), before);
    let build = session(
        dir,
        &["session", "build", "--out", "plan.glb", "--dry-run"],
        0,
    );
    assert_eq!(build["artifacts"], json!([]));
    assert_eq!(
        build["data"]["planned_artifacts"][0]["filename"],
        "plan.glb"
    );
    assert!(!dir.join("plan.glb").exists());
    assert_eq!(fs::read_dir(dir.join("work/pins")).unwrap().count(), 0);
}

#[test]
fn invalid_flags_exit_two_and_domain_errors_still_emit_one_object() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let initialized = init(dir);
    let head = expected(&initialized["head"]);
    for args in [
        vec![
            "session",
            "undo",
            "--expected-head",
            &head,
            "--force-latest",
        ],
        vec!["session", "undo", "--expected-head", "not-a-head"],
        vec![
            "session",
            "edit",
            "--ops-file",
            "-",
            "--set",
            "param.width=1",
        ],
        vec!["session", "edit", "--ops-json", "[]", "--mode", "clay"],
        vec!["session", "materialize", "--artifact", "missing"],
        vec!["session", "rollback", "--checkpoint", "tag", "--genesis"],
    ] {
        let output = run(
            dir,
            &[args.as_slice(), &["--session", "work", "--json"]].concat(),
        );
        exit(&output, 2);
        assert!(output.stdout.is_empty());
    }
    let unavailable = json_output(
        &run(
            dir,
            &["session", "status", "--session", "unknown", "--json"],
        ),
        1,
    );
    assert_eq!(unavailable["ok"], false);
    assert!(unavailable["error_kind"].is_string());
    assert!(unavailable["head"].is_null());
}

#[cfg(unix)]
#[path = "support/m5_signals.rs"]
mod signals;
