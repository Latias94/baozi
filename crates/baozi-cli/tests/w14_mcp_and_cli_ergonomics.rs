#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Command};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

const MAIN: &str =
    "bzi 1\nuse \"./part.bzi\" as part\nbody = part.block()\nroot { source: body, name: body }\n";
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

fn part(height: u32) -> String {
    format!("bzi 1\npart block() -> shape {{ box(10mm, 10mm, {height}mm) }}\n")
}

#[track_caller]
fn run(dir: &Path, args: &[&str], status: i32) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(status),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    if status == 2 {
        return Value::Null;
    }
    serde_json::from_slice(&result.stdout).unwrap()
}

#[track_caller]
fn render(server: &mut mcp_stdio::Server, height_mm: f64) -> Value {
    let response = server.request(
        json!("render"),
        "tools/call",
        json!({"name": "query", "arguments": {
            "action": "render", "mode": "shaded", "layout": "single", "view": "front", "size": 80,
            "vlm_hud": true, "section_plane": "+z=999mm", "focus_part": "body", "ghost_alpha": 0.2,
            "ssao": true, "no_grid": true, "no_overlay": true
        }}),
    );
    let receipt = mcp_stdio::tool_result(&response, false);
    assert_images(&response, 1);
    if let Some(artifact) = receipt["artifacts"].as_array().unwrap().first() {
        let stored = server.call(
            "query",
            json!({"action":"read_artifact", "artifact_id":artifact["artifact_id"],
                "store_instance_id":artifact["store_instance_id"]}),
            false,
        );
        assert_eq!(stored["artifact_chunk"]["eof"], true);
        assert_eq!(
            stored["artifact_chunk"]["data_base64"],
            response["result"]["content"][1]["data"]
        );
    }
    let data = &receipt["data"];
    assert!(
        (data["bounds"]["extents_mm"][2].as_f64().unwrap() - height_mm).abs() < 0.001,
        "{data}"
    );
    assert_eq!(
        data["diagnostics"][0]["code"],
        "render.section_plane_outside_bounds"
    );
    assert_eq!(data["layout"], "single");
    assert_eq!(receipt["committed"], false);
    receipt
}

#[track_caller]
fn assert_images(response: &Value, count: usize) {
    let content = response["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), count + 1);
    assert_eq!(content[0]["type"], "text");
    let mut bytes = 0;
    for image in &content[1..] {
        assert_eq!(image["type"], "image");
        assert_eq!(image["mimeType"], "image/png");
        let png = STANDARD.decode(image["data"].as_str().unwrap()).unwrap();
        assert!(png.starts_with(PNG_MAGIC));
        bytes += png.len();
    }
    assert!(bytes <= 4 * 1024 * 1024);
}

#[test]
fn mcp_renders_disk_changes_and_undo_stays_stable() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("main.bzi"), MAIN).unwrap();
    fs::write(dir.join("part.bzi"), part(10)).unwrap();
    let mut server = mcp_stdio::Server::start(
        dir,
        &[
            "--init",
            "--recipe",
            "main.bzi",
            "--asset-root",
            ".",
            "--export-root",
            ".",
        ],
    );
    server.init("2025-03-26");
    let first = render(&mut server, 10.0);
    fs::write(dir.join("part.bzi"), part(50)).unwrap();
    let second = render(&mut server, 50.0);
    assert_eq!(
        second["head"]["commit_seq"].as_u64().unwrap(),
        first["head"]["commit_seq"].as_u64().unwrap() + 1
    );
    let log = server.call("history", json!({"action":"log", "limit":1}), false);
    assert_eq!(log["data"]["commits"][0]["message"], "external_sync");
    let undo = server.call(
        "history",
        json!({"action":"undo", "request_id":"undo-sync", "expected_head":"force_latest"}),
        false,
    );
    let inspected = server.call("query", json!({"action":"inspect"}), false);
    assert_eq!(inspected["head"], undo["head"]);
    assert_eq!(inspected["head"]["recipe_rev"], first["head"]["recipe_rev"]);
    assert!(
        inspected["data"]["recipe"]["defs"]
            .as_object()
            .unwrap()
            .values()
            .any(|def| {
                def["op"] == "box"
                    && def["size"][2]
                        .as_f64()
                        .is_some_and(|height| (height - 0.01).abs() < 1e-8)
            }),
        "{inspected}"
    );
    server.finish(0);
    let mut restarted = mcp_stdio::Server::start(dir, &["--asset-root", "."]);
    restarted.init("2025-03-26");
    assert_eq!(render(&mut restarted, 10.0)["head"], undo["head"]);
    restarted.finish(0);
}

#[test]
fn mcp_syncs_nested_modules_and_verified_writes_from_cli_binding() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("nested")).unwrap();
    fs::write(
        dir.join("main.bzi"),
        MAIN.replace("./part.bzi", "./nested/wrapper.bzi"),
    )
    .unwrap();
    fs::write(
        dir.join("nested/wrapper.bzi"),
        concat!(
            "bzi 1\nuse \"../part.bzi\" as leaf\n",
            "part block() -> shape { leaf.block() }\n"
        ),
    )
    .unwrap();
    fs::write(dir.join("part.bzi"), part(10)).unwrap();
    let applied = run(
        dir,
        &[
            "session",
            "apply",
            "main.bzi",
            "--session",
            "work",
            "--init",
        ],
        0,
    );
    let mut server = mcp_stdio::Server::start(dir, &["--asset-root", "."]);
    server.init("2025-03-26");
    assert_eq!(render(&mut server, 10.0)["head"], applied["head"]);
    fs::write(dir.join("part.bzi"), part(20)).unwrap();
    let synced = render(&mut server, 20.0);
    let write = json!({"request_id":"write-module", "expected_head":"force_latest", "ops":[{
        "op":"write_module", "path":"./part.bzi", "content":part(50)
    }], "outputs":{"renders":[{"filename":"edit.png", "size":64}]}});
    let mut invalid = write.clone();
    invalid["ops"][0]["content"] = json!("bzi 1\npart block() -> shape { box(0mm, 0mm, 0mm) }\n");
    assert_eq!(server.call("edit", invalid, true)["head"], synced["head"]);
    assert_eq!(fs::read_to_string(dir.join("part.bzi")).unwrap(), part(20));
    let response = server.request(
        json!("module"),
        "tools/call",
        json!({"name":"edit", "arguments":write}),
    );
    let written = mcp_stdio::tool_result(&response, false);
    assert_images(&response, 1);
    assert_eq!(written["committed"], true);
    assert_eq!(
        written["head"]["commit_seq"].as_u64().unwrap(),
        synced["head"]["commit_seq"].as_u64().unwrap() + 1
    );
    assert_eq!(fs::read_to_string(dir.join("part.bzi")).unwrap(), part(50));
    assert_eq!(server.call("edit", write, false)["head"], written["head"]);
    assert_eq!(render(&mut server, 50.0)["head"], written["head"]);
    server.finish(0);

    let undo = run(dir, &["session", "undo", "--session", "work"], 0);
    let mut restarted = mcp_stdio::Server::start(dir, &["--asset-root", "."]);
    restarted.init("2025-03-26");
    assert_eq!(render(&mut restarted, 20.0)["head"], undo["head"]);
    fs::write(dir.join("part.bzi"), part(60)).unwrap();
    assert_ne!(render(&mut restarted, 60.0)["head"], undo["head"]);
    restarted.finish(0);
}

#[test]
fn mcp_sync_preserves_bound_parameters_and_captures_new_kitbash_assets() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("cube.bzi"),
        "bzi 1\nbody = box(10mm, 10mm, 10mm)\nroot { source: body }\n",
    )
    .unwrap();
    run(dir, &["build", "cube.bzi", "cube.glb"], 0);
    fs::copy(dir.join("cube.glb"), dir.join("replacement.glb")).unwrap();
    fs::write(
        dir.join("main.bzi"),
        MAIN.replace(
            "body = part.block()",
            "param h: length = 10mm\nbody = part.block(h)",
        ),
    )
    .unwrap();
    let module = |asset: &str, extra_mm: u32| {
        format!(
            "bzi 1\npart block(h: length) -> shape {{ external_part(\"{asset}\") | fit_bounds {{target_extent_m:h + {extra_mm}mm}} }}\n"
        )
    };
    fs::write(dir.join("part.bzi"), module("cube.glb", 0)).unwrap();
    let deps = run(dir, &["inspect", "main.bzi", "--deps"], 0);
    assert!(
        deps.as_array()
            .unwrap()
            .iter()
            .any(|dep| { dep["kind"] == "model_part" && dep["reference"] == "cube.glb" })
    );
    let applied = run(
        dir,
        &[
            "session",
            "apply",
            "main.bzi",
            "--session",
            "work",
            "--init",
            "--asset-root",
            ".",
            "-P",
            "h=30mm",
        ],
        0,
    );
    let mut server = mcp_stdio::Server::start(dir, &["--asset-root", "."]);
    server.init("2025-03-26");
    let preview = |server: &mut mcp_stdio::Server, extent: f64| {
        let result = server.request(
            json!(1),
            "tools/call",
            json!({"name":"query", "arguments":{"action":"render", "size":64}}),
        );
        assert_images(&result, 1);
        let receipt = mcp_stdio::tool_result(&result, false);
        for size in receipt["data"]["bounds"]["extents_mm"].as_array().unwrap() {
            assert!((size.as_f64().unwrap() - extent).abs() < 0.001, "{receipt}");
        }
        receipt
    };
    assert_eq!(preview(&mut server, 30.0)["head"], applied["head"]);
    fs::write(dir.join("part.bzi"), module("replacement.glb", 10)).unwrap();
    let synced = preview(&mut server, 40.0);
    let inspect = server.call("query", json!({"action":"inspect"}), false);
    assert!(
        inspect["data"]["revision"]["asset_lock"]["assets"]
            .get("replacement.glb")
            .is_some()
    );
    let updated = server.call("edit", json!({"request_id":"kitbash-module", "expected_head":"force_latest", "ops":[{"op":"write_module", "path":"./part.bzi", "content":module("cube.glb", 20)}]}), false);
    assert_eq!(
        updated["head"]["commit_seq"].as_u64().unwrap(),
        synced["head"]["commit_seq"].as_u64().unwrap() + 1
    );
    assert_eq!(preview(&mut server, 50.0)["head"], updated["head"]);
    server.finish(0);
}

#[test]
fn mcp_build_attaches_render_and_visual_diff_images_with_count_budget() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("main.bzi"), MAIN).unwrap();
    fs::write(dir.join("part.bzi"), part(10)).unwrap();
    let mut server = mcp_stdio::Server::start(dir, &["--init", "--recipe", "main.bzi"]);
    server.init("2025-03-26");
    let first = render(&mut server, 10.0);
    fs::write(dir.join("part.bzi"), part(30)).unwrap();
    let response = server.request(json!("build"), "tools/call", json!({"name":"build", "arguments":{
        "renders":[{"filename":"preview.png", "size":64}],
        "visual_diff":{"against":{"commit":first["head"]["head_commit"]}, "render":{"filename":"diff.png", "size":64}}
    }}));
    let built = mcp_stdio::tool_result(&response, false);
    assert_images(&response, 2);
    assert_eq!(built["artifacts"].as_array().unwrap().len(), 2);
    assert_eq!(built["data"]["visual_diff"]["verdict"], "different");
    let renders = (0..5)
        .map(|index| json!({"filename":format!("view-{index}.png"), "size":64}))
        .collect::<Vec<_>>();
    let response = server.request(
        json!("capped"),
        "tools/call",
        json!({"name":"build", "arguments":{"renders":renders}}),
    );
    let capped = mcp_stdio::tool_result(&response, false);
    assert_images(&response, 4);
    assert_eq!(capped["artifacts"].as_array().unwrap().len(), 5);
    assert_eq!(
        capped["inline_images"],
        json!({"truncated":true,"attached":4,"omitted":1})
    );
    assert_eq!(capped["head"], built["head"]);
    server.finish(0);
    fs::write(dir.join("part.bzi"), part(50)).unwrap();
    let mut read_only = mcp_stdio::Server::start(dir, &["--read-only", "--asset-root", "."]);
    read_only.init("2025-03-26");
    let preview = render(&mut read_only, 30.0);
    assert_eq!(preview["head"], built["head"]);
    assert!(preview["artifacts"].as_array().unwrap().is_empty());
    read_only.finish(0);
}

#[test]
fn mcp_catalog_budget_and_invalid_arguments() {
    let temp = tempfile::tempdir().unwrap();
    let mut server = mcp_stdio::Server::start(temp.path(), &["--init"]);
    server.init("2025-03-26");
    server.list_tools(json!("tools"), "2025-03-26");
    let reply = server.request(
        json!(1),
        "tools/call",
        json!({"name":"query", "arguments":{"action":"diff"}}),
    );
    assert_eq!(reply["error"]["code"], -32602);
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("Usage") && message.contains("against"),
        "{message}"
    );
    server.finish(0);
}

#[test]
fn cli_recipes_render_lint_diff_and_sweep_directly() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("arm.bzi"), MAIN).unwrap();
    fs::write(dir.join("part.bzi"), part(10)).unwrap();
    let inspect = run(dir, &["inspect", "arm.bzi", "--parts"], 0);
    assert!(
        inspect["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .any(|label| label.as_str().unwrap().contains("body"))
    );
    let deps = run(dir, &["inspect", "arm.bzi", "--deps"], 0);
    assert!(
        deps.as_array()
            .unwrap()
            .iter()
            .any(|item| item["reference"] == "part.bzi")
    );
    assert_eq!(
        run(dir, &["inspect", "arm.bzi", "--scenes"], 0)[0]["index"],
        0
    );
    let sweep = run(
        dir,
        &[
            "lint",
            "arm.bzi",
            "--kinematic-sweep",
            "--fail-on",
            "warning",
        ],
        1,
    );
    assert_eq!(sweep["passed"], false);
    assert_eq!(sweep["findings"][0]["code"], "kinematic_sweep.no_joints");
    assert_eq!(
        run(dir, &["lint", "arm.bzi", "--kinematic-sweep"], 0)["passed"],
        true
    );

    let bounded = "bzi 1\nparam h: length = 20mm [10mm..=50mm]\nbody = box(10mm, 10mm, h)\nroot { source: body }\n";
    fs::write(dir.join("param.bzi"), bounded).unwrap();
    let preview = run(
        dir,
        &[
            "render",
            "param.bzi",
            "out.png",
            "-P",
            "h=30mm",
            "--size",
            "64",
        ],
        0,
    );
    let coverage = &preview["outputs"][0]["coverage"];
    let extent =
        coverage["bounds_max"][2].as_f64().unwrap() - coverage["bounds_min"][2].as_f64().unwrap();
    assert!((extent - 0.03).abs() < 1e-8, "{preview}");
    assert!(
        fs::read(dir.join("out.png"))
            .unwrap()
            .starts_with(PNG_MAGIC)
    );

    fs::write(dir.join("gripper.bzi"), "bzi 1\nparam open: length = 10mm\nbody = box(10mm, 10mm, 10mm)\nroot { source: body, translate: [open, 0, 0] }\n").unwrap();
    let diff = run(
        dir,
        &[
            "diff",
            "gripper.bzi",
            "gripper.bzi",
            "--left-param",
            "open=0mm",
            "--right-param",
            "open=30mm",
        ],
        3,
    );
    assert_eq!(diff["equal"], false, "{diff}");

    let check = ["check", "param.bzi", "--sweep-params"];
    fs::write(
        dir.join("param.bzi"),
        format!("{bounded}assert h <= 50mm\n"),
    )
    .unwrap();
    let cases = run(dir, &check, 0);
    assert_eq!(cases["param_sweep"].as_array().unwrap().len(), 3);
    assert_eq!(cases["param_sweep"][2]["passed"], true);
    fs::write(dir.join("param.bzi"), format!("{bounded}assert h < 50mm\n")).unwrap();
    let failed = run(dir, &check, 1);
    assert_eq!(failed["param_sweep"][0]["passed"], true);
    assert_eq!(failed["param_sweep"][1]["passed"], true);
    assert_eq!(failed["param_sweep"][2]["case"], "max");
    assert_eq!(
        failed["param_sweep"][2]["diagnostics"][0]["code"],
        "bzi.assertion_failed"
    );
    run(dir, &["check", "asset.glb", "--sweep-params"], 2);
}

#[test]
fn cli_json_recipes_and_common_side_specific_parameters() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("part.json"),
        json!({
            "schema_version":1,
            "params":{"h":{"type":"float", "default":0.02, "min":0.01, "max":0.05}},
            "defs":{"body":{"op":"box", "size":[0.01, 0.01, {"$param":"h"}]}},
            "roots":[{"source":"body"}]
        })
        .to_string(),
    )
    .unwrap();
    let inspect = run(
        dir,
        &[
            "inspect",
            "part.json",
            "-P",
            "h=0.03",
            "--quality",
            "draft",
            "--tree",
            "--features",
        ],
        0,
    );
    assert!(inspect["quality"].is_object());
    assert!(inspect["features"].is_object());
    assert!(inspect["tree"].is_array());
    assert!(
        (inspect["bounds"]["max"][2].as_f64().unwrap()
            - inspect["bounds"]["min"][2].as_f64().unwrap()
            - 0.03)
            .abs()
            < 1e-8
    );
    let lint = run(
        dir,
        &[
            "lint",
            "part.json",
            "-P",
            "h=0.03",
            "--quality",
            "draft",
            "--check-contacts",
            "--target",
            "web",
            "--for-export",
            "glb",
        ],
        0,
    );
    assert_eq!(lint["passed"], true);
    assert!(lint["contacts"].is_object());
    assert!(lint["export_simulation"].is_object());
    let sweep = run(dir, &["check", "part.json", "--sweep-params"], 0);
    let cases = sweep["param_sweep"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    assert!(cases.iter().all(|case| case["passed"] == true));
    assert_eq!(cases[2]["value"], 0.05);
    run(
        dir,
        &[
            "render",
            "part.json",
            "view.png",
            "-P",
            "h=0.03",
            "--size",
            "64",
        ],
        0,
    );
    assert!(
        fs::read(dir.join("view.png"))
            .unwrap()
            .starts_with(PNG_MAGIC)
    );
    run(dir, &["build", "part.json", "part.glb", "-P", "h=0.03"], 0);
    let same = run(
        dir,
        &[
            "diff",
            "part.json",
            "part.json",
            "-P",
            "h=0.01",
            "--left-param",
            "h=0.03",
            "--right-param",
            "h=0.03",
        ],
        0,
    );
    assert_eq!(same["equal"], true);
    let different = run(
        dir,
        &[
            "diff",
            "part.json",
            "part.json",
            "-P",
            "h=0.03",
            "--right-param",
            "h=0.05",
        ],
        3,
    );
    assert_eq!(different["equal"], false);
    let mixed = run(dir, &["diff", "part.glb", "part.json", "-P", "h=0.05"], 3);
    assert!(
        mixed["differences"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["path"] == "bounds")
    );
}

#[test]
fn parameter_sweep_retains_caller_overrides_on_other_parameters() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("bounded.bzi"),
        concat!(
            "bzi 1\nparam h: length = 45mm [10mm..50mm]\n",
            "param clearance: length = 45mm [25mm..=60mm]\n",
            "body = box(10mm, 10mm, h)\nroot { source: body }\nassert h <= clearance\n"
        ),
    )
    .unwrap();
    let sweep = run(
        dir,
        &[
            "check",
            "bounded.bzi",
            "--sweep-params",
            "-P",
            "h=20mm",
            "-P",
            "clearance=50mm",
        ],
        0,
    );
    let cases = sweep["param_sweep"].as_array().unwrap();
    assert_eq!(cases.len(), 6);
    assert!(cases.iter().all(|case| case["passed"] == true));
    let failed = run(dir, &["check", "bounded.bzi", "--sweep-params"], 1);
    let failures = failed["param_sweep"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case["passed"] == false)
        .map(|case| (&case["param"], &case["case"]))
        .collect::<Vec<_>>();
    assert_eq!(
        failures,
        vec![
            (&json!("clearance"), &json!("min")),
            (&json!("h"), &json!("max"))
        ]
    );
}

#[test]
fn parameter_sweep_stops_on_static_errors_but_checks_value_failures() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let entry = dir.join("sweep.bzi");
    let args = ["check", "sweep.bzi", "--sweep-params"];
    let prefix = "bzi 1\nparam h: length = 20mm [10mm..=30mm]\n";
    for body in [
        "@\n",
        "body = box(true, 10mm, h)\nnode { source: body }\n",
        "body = group { children: [{ source: body }] }\nnode { source: body }\n",
        "option up_axis = agnostic\nbody = box(10mm, 10mm, h)\nnode { source: body }\n",
    ] {
        fs::write(&entry, format!("{prefix}{body}")).unwrap();
        let invalid = run(dir, &args, 1);
        assert_eq!(invalid["param_sweep"], json!([]), "{body}");
        assert!(
            invalid["files"][0]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| diagnostic["severity"] == "error")
        );
    }

    fs::write(&entry, format!("{prefix}body = box(10mm, 10mm, h)\nnode {{ source: body }}\nassert h < 20mm, \"too tall\"\n")).unwrap();
    let value_failure = run(dir, &args, 1);
    assert_eq!(value_failure["param_sweep"][0]["passed"], true);
    assert_eq!(
        value_failure["param_sweep"][1]["diagnostics"][0]["code"],
        "bzi.assertion_failed"
    );
    assert_eq!(value_failure["param_sweep"][2]["passed"], false);
}

#[test]
fn section_warning_and_witness_flags_are_machine_readable() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("overlap.bzi"), concat!("bzi 1\nbody = box(20mm, 20mm, 20mm)\n",
        "root { source: body, name: first }\nroot { source: body, name: second, translate: [5mm, 0, 0] }\n")).unwrap();
    for args in [
        ["render", "overlap.bzi", "--out", "render.png"],
        ["build", "overlap.bzi", "--render", "build.png"],
    ] {
        let report = run(
            dir,
            &[&args[..], &["--section-plane", "+z=999mm", "--size", "64"]].concat(),
            0,
        );
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["code"] == "render.section_plane_outside_bounds")
        );
    }
    let lint = run(dir, &["lint", "overlap.bzi", "--check-contacts"], 1);
    let args = lint["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|finding| finding["suggested_render_args"].as_array())
        .expect("a contact witness should suggest render flags");
    let args = args
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(args.contains(&"--vlm-hud") && args.contains(&"--mode"));
    let build = run(
        dir,
        &["build", "overlap.bzi", "--dry-run", "--check-contacts"],
        1,
    );
    assert!(
        build["lint"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["code"] == "contact.intersecting"
                    && finding["suggested_render_args"] == json!(args)
            })
    );
    run(
        dir,
        &[
            &["render", "overlap.bzi", "witness.png", "--size", "64"][..],
            &args,
        ]
        .concat(),
        0,
    );
}
