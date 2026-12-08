use baozi::model::recipe::text::{TextParseBudget, format_recipe_bzi};
use baozi::model::{ModelBudget, Recipe};

use super::{PARTS, decode, digest, fs, json, report, run};

#[test]
fn check_rejects_the_same_invalid_graph_in_json_and_bzi() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let base = json!({
        "schema_version": 1,
        "defs": {"body": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"source": "body", "name": "placed"}],
    });
    let assert_invalid = |value: serde_json::Value, message: &str| {
        let recipe: Recipe = serde_json::from_value(value.clone()).unwrap();
        let bzi = format_recipe_bzi(&recipe, &budget, &limits).unwrap();
        for (file, source) in [("graph.json", value.to_string()), ("graph.bzi", bzi)] {
            fs::write(dir.join(file), source).unwrap();
            let result = report(dir, &["check", file, "--json"], 1);
            assert!(result["files"][0]["lowered_digest"].is_null(), "{result}");
            assert!(
                result["files"][0]["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| {
                        item["severity"] == "error"
                            && item["message"].as_str().unwrap().contains(message)
                    }),
                "{file}: expected {message:?}, got {result}"
            );
        }
    };
    let socket = json!({"name": "pin", "origin": [0, 0, 0], "up": [0, 1, 0], "forward": [0, 0, 1]});
    let mut value = base.clone();
    value["defs"]["mount"] = json!({"op": "attach_socket", "target": "body", "target_socket": {"named": "pin"},
        "child": "body", "child_socket": {"anchor": "center"}});
    assert_invalid(value.clone(), "missing socket");
    value["defs"]["pinned"] =
        json!({"op": "define_sockets", "source": "body", "sockets": [socket]});
    value["defs"]["union"] =
        json!({"op": "boolean", "operation": "union", "left": "pinned", "right": "body"});
    value["defs"]["mount"]["target"] = json!("union");
    assert_invalid(value.clone(), "missing socket");
    value["defs"]["pinned"]["sockets"] = json!([socket, socket]);
    assert_invalid(value, "duplicate socket");

    let mut value = base.clone();
    value["roots"][0]["attach"] = json!({"kind": "on_top"});
    assert_invalid(value, "requires a parent placement");

    let mut value = base.clone();
    value["skeletons"] = json!({"rig": {"joints": [{"name": "base", "parent": "missing"}]}});
    assert_invalid(value.clone(), "unknown parent");
    value["skeletons"]["rig"]["joints"] = json!([{"name": "base"}]);
    value["roots"][0]["skin"] =
        json!({"skeleton": "rig", "weights": {"kind": "rigid", "joint": "missing"}});
    assert_invalid(value, "unknown joint");

    let mut value = base.clone();
    value["animations"] = json!([{"target": "missing", "timestamps": [0, 1],
        "values": {"translation": [[0, 0, 0], [1, 0, 0]]}}]);
    assert_invalid(value, "unknown animation placement or joint \"missing\"");
    let mut value = base;
    value["motions"] = json!([{"kind": "spin", "target": "missing", "axis": [0, 1, 0],
        "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": 90}]);
    assert_invalid(value, "unknown animation placement or joint \"missing\"");
}

#[test]
fn check_detects_json_checkout_content_in_a_bzi_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("parts.bzi"), PARTS).unwrap();
    run(
        dir,
        &[
            "session",
            "apply",
            "parts.bzi",
            "--init",
            "--session",
            "work",
        ],
        None,
        0,
    );
    run(
        dir,
        &[
            "session",
            "checkout",
            "--session",
            "work",
            "--out",
            "model.bzi",
        ],
        None,
        0,
    );
    let source = fs::read_to_string(dir.join("model.bzi")).unwrap();
    assert!(source.starts_with('{'));
    let mut file = report(dir, &["check", "model.bzi", "--json"], 0);
    assert_eq!(file["files"][0]["lowered_digest"], digest(dir, "work"));
    file["files"][0]["path"] = json!("-");
    assert_eq!(
        file,
        decode(run(dir, &["check", "-", "--json"], Some(&source), 0))
    );
    fs::write(dir.join("parts.json"), PARTS).unwrap();
    let bzi = report(dir, &["check", "parts.bzi", "--json"], 0);
    let bzi_as_json = report(dir, &["check", "parts.json", "--json"], 0);
    assert_eq!(
        bzi["files"][0]["lowered_digest"],
        bzi_as_json["files"][0]["lowered_digest"]
    );
}

#[test]
fn check_rejects_malformed_or_duplicate_param_flags_as_usage_errors() {
    let temp = tempfile::tempdir().unwrap();
    for (flags, expected) in [
        (&["--param", "width"][..], "expected --param KEY=VALUE"),
        (
            &["--param", "width=2m", "--param", "width=3m"][..],
            "duplicate --param key",
        ),
    ] {
        let output = run(
            temp.path(),
            &[&["check", "-", "--json"][..], flags].concat(),
            None,
            2,
        );
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }
}

#[test]
fn build_reports_signed_loop_indices_without_changing_the_numeric_array() {
    let temp = tempfile::tempdir().unwrap();
    for (range, index) in [("-1..1", -1), ("2..4", 2)] {
        let source = format!("bzi 1\nfor i in {range} {{ assert i == 0, \"unexpected index\" }}\n");
        fs::write(temp.path().join("loop.bzi"), source).unwrap();
        let output = run(
            temp.path(),
            &["build", "loop.bzi", "--out", "unused.glb", "--json"],
            None,
            1,
        );
        let marker = format!("loop iterations [{index}]");
        assert!(String::from_utf8_lossy(&output.stderr).contains(&marker));
        let result = decode(output);
        let diagnostic = result["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["code"] == "build.failed")
            .unwrap();
        assert_eq!(
            diagnostic["location"]["loop_iterations"],
            json!([index]),
            "{diagnostic}"
        );
        assert!(diagnostic["message"].as_str().unwrap().contains(&marker));
    }
}

#[cfg(unix)]
#[test]
fn fmt_refuses_read_only_targets_and_preserves_writable_modes() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("rough.bzi");
    let rough = "bzi 1\nbody=box(1m,1m,1m)\n";
    fs::write(&path, rough).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let result = report(temp.path(), &["fmt", "rough.bzi", "--json"], 1);
    assert!(
        result["files"][0]["error"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{result}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), rough);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o444
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(
        report(temp.path(), &["fmt", "rough.bzi", "--json"], 0)["files"][0]["changed"],
        true
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[test]
fn bzi_cli_parameters_reject_bad_decimals_and_accept_scientific_notation() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("parts.bzi"), PARTS).unwrap();
    run(
        dir,
        &[
            "session",
            "apply",
            "parts.bzi",
            "--init",
            "--session",
            "work",
        ],
        None,
        0,
    );
    let baseline = digest(dir, "work");
    for (value, status) in [("1x2mm", 1), ("1+2mm", 1), ("1.5e-2m", 0)] {
        let param = format!("width={value}");
        let set = format!("param.{param}");
        let check = report(
            dir,
            &["check", "parts.bzi", "--param", &param, "--json"],
            status,
        );
        assert_eq!(check["passed"], status == 0);
        let build = report(
            dir,
            &[
                "build",
                "parts.bzi",
                "--param",
                &param,
                "--dry-run",
                "--out",
                "parts.glb",
                "--json",
            ],
            status,
        );
        report(
            dir,
            &[
                "session",
                "apply",
                "parts.bzi",
                "--session",
                "work",
                "--param",
                &param,
                "--dry-run",
                "--json",
            ],
            status,
        );
        let edit = report(
            dir,
            &[
                "session",
                "edit",
                "--session",
                "work",
                "--set",
                &set,
                "--json",
            ],
            status,
        );
        if status == 0 {
            assert_eq!(build["resolved_params"]["width"], 0.015);
            assert_eq!(edit["committed"], true);
            assert_eq!(digest(dir, "work"), check["files"][0]["lowered_digest"]);
            assert_eq!(digest(dir, "work"), build["recipe_digest"]);
        } else {
            assert_eq!(digest(dir, "work"), baseline);
        }
    }
}
