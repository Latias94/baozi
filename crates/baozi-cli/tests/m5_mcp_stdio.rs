#![forbid(unsafe_code)]

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[path = "support/m5_assets.rs"]
mod assets;

#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

use mcp_stdio::{Server, initialize_params, tool_result};

#[test]
fn cli_and_mcp_resolve_describe_aliases_to_canonical_operations() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let mut server = Server::start(dir, &["--init"]);
    server.init("2025-03-26");
    for (alias, category, canonical) in [
        ("skeleton", "edit_ops", "upsert_skeleton"),
        ("animation", "edit_ops", "upsert_animation"),
        ("motion", "edit_ops", "upsert_motion"),
        ("material", "edit_ops", "upsert_material"),
        ("texture", "edit_ops", "upsert_texture"),
        ("decal", "node_ops", "project_decal"),
        ("sketch", "node_ops", "project_decal"),
        ("caution_stripes", "node_ops", "project_decal"),
        ("radial_dial", "node_ops", "project_decal"),
        ("badge", "node_ops", "project_decal"),
        ("translate", "node_ops", "transform"),
        ("paint", "node_ops", "paint_material"),
        ("joint", "edit_ops", "upsert_root"),
        ("set_texture", "edit_ops", "upsert_texture"),
    ] {
        let description = cli(dir, &["describe", alias], 0);
        assert_eq!(description[category][0]["name"], canonical);
        assert_eq!(description, cli(dir, &["describe", canonical], 0));
        let response = server.call("query", json!({ "action": "describe", "op": alias }), false);
        assert_eq!(response["data"], description, "alias {alias}");
    }
    server.finish(0);
}

#[test]
fn negotiates_both_versions_and_enforces_lifecycle() {
    for (offer, selected) in [
        ("2024-11-05", "2024-11-05"),
        ("2025-03-26", "2025-03-26"),
        ("2026-01-01", "2025-03-26"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut server = Server::start(dir.path(), &["--init"]);
        let early = server.request(json!(1), "tools/list", json!({}));
        assert!(early.get("error").is_some());
        let init = server.init(offer);
        assert_eq!(init["protocolVersion"], selected);
        assert_eq!(
            init["capabilities"],
            json!({"tools": {"listChanged": false}})
        );
        assert_eq!(
            init["serverInfo"],
            json!({"name": "baozi", "version": env!("CARGO_PKG_VERSION")})
        );
        assert_eq!(
            server.request(json!("ping"), "ping", json!({}))["result"],
            json!({})
        );
        let tools = server.list_tools(json!(2), selected);
        let tools = tools["result"]["tools"].as_array().unwrap();
        assert_eq!(
            tools
                .iter()
                .map(|tool| tool["name"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["edit", "history", "query", "build"]
        );
        assert!(
            tools
                .iter()
                .all(|tool| tool["inputSchema"]["type"] == "object")
        );
        assert_eq!(
            tools[3]["inputSchema"]["properties"]["pose"],
            json!({"type": "object"})
        );
        assert_eq!(
            server.call("history", json!({"action": "status"}), false)["head"]["commit_seq"],
            0
        );
        server.finish(0);
    }
}

const ENTRY: &str = "bzi 1\nbody = box(10mm, 10mm, 10mm)\nnode { source: body }\n";
const HELPER: &str =
    "bzi 1\noption up_axis = agnostic\npart make() -> shape { box(10mm, 10mm, 20mm) }\n";
const IMPORTING_ENTRY: &str =
    "bzi 1\nuse \"./helper.bzi\" as helper\nbody = helper.make()\nnode { source: body }\n";
const SKINNED_CARD: &str = r#"bzi 1
option up_axis = +Y
skeleton rig { joints: [{ name: base }] }
body = box(20mm, 2mm, 20mm)
card = body | project_decal(
    top,
    planar { origin: [0mm, 1mm, 0mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
        width: 20mm, height: 20mm, max_depth: 1mm, front_facing_only: true },
    text { text: "OK" }, 64, 2, mode = mesh_card
)
node { name: panel, source: card, skin: { skeleton: rig, weights: { kind: rigid, joint: base } } }
"#;

fn write_module(id: &str, path: &str, content: &str) -> Value {
    json!({"request_id":id, "expected_head":"force_latest",
        "ops":[{"op":"write_module", "path":path, "content":content}]})
}

#[test]
fn mcp_authors_a_helper_and_an_entry_without_external_writes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let entry = dir.join("entry.bzi");
    fs::write(&entry, ENTRY).unwrap();
    let mut server = Server::start(dir, &["--init", "--recipe", "entry.bzi"]);
    server.init("2025-03-26");
    let before = server.call("query", json!({"action":"summary"}), false);
    let create = write_module("helper", "./helper.bzi", HELPER);
    let helper = server.call("edit", create.clone(), false);
    assert_eq!(helper["committed"], true);
    assert_eq!(helper["head"]["recipe_rev"], before["head"]["recipe_rev"]);
    assert_eq!(fs::read_to_string(dir.join("helper.bzi")).unwrap(), HELPER);
    assert_eq!(fs::read_to_string(&entry).unwrap(), ENTRY);
    assert_eq!(server.call("edit", create, false)["replayed"], true);

    let updated_source = HELPER.replace("20mm", "30mm");
    let updated = server.call(
        "edit",
        write_module("update-helper", "helper.bzi", &updated_source),
        false,
    );
    assert_eq!(updated["committed"], true);
    assert_eq!(updated["head"]["recipe_rev"], before["head"]["recipe_rev"]);
    assert_eq!(
        fs::read_to_string(dir.join("helper.bzi")).unwrap(),
        updated_source
    );

    let written = server.call(
        "edit",
        write_module("entry", "entry.bzi", IMPORTING_ENTRY),
        false,
    );
    assert_eq!(written["committed"], true);
    assert_ne!(written["head"]["recipe_rev"], helper["head"]["recipe_rev"]);
    assert_eq!(fs::read_to_string(&entry).unwrap(), IMPORTING_ENTRY);
    for path in ["../escape.bzi", "./evil.txt", "./sub/../escape.bzi"] {
        let error = server.call("edit", write_module(path, path, HELPER), true);
        assert_eq!(error["code"], "path_excluded", "{path}: {error}");
        assert_eq!(error["head"], written["head"]);
    }
    let unknown = server.call(
        "query",
        json!({"action":"describe", "topic":"unknown"}),
        true,
    );
    assert!(
        unknown["message"]
            .as_str()
            .unwrap()
            .contains("unknown topic")
    );
    server.finish(0);
}

#[test]
fn mcp_recovers_the_entry_live_and_at_startup() {
    for fresh in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let entry = dir.join("entry.bzi");
        let broken = "bzi 1\n@\n";
        fs::write(&entry, if fresh { broken } else { ENTRY }).unwrap();
        fs::write(dir.join("helper.bzi"), HELPER).unwrap();
        let mut server = Server::start(dir, &["--init", "--recipe", "entry.bzi"]);
        server.init("2025-03-26");
        if !fresh {
            server.call("query", json!({"action":"status"}), false);
            fs::write(&entry, broken).unwrap();
        }
        let status = server.call("query", json!({"action":"status"}), true);
        assert_eq!(status["head"]["commit_seq"], u64::from(!fresh));
        let summary = server.call("query", json!({"action":"summary"}), true);
        assert_eq!(summary["data"], status["data"]);
        if !fresh {
            let mut reader = Server::start(dir, &["--read-only", "--recipe", "entry.bzi"]);
            reader.init("2025-03-26");
            let read_only = reader.call("query", json!({"action":"status"}), true);
            assert_eq!(read_only["head"], status["head"]);
            assert_eq!(read_only["data"], status["data"]);
            reader.finish(0);
        }
        let rejected = server.call(
            "edit",
            write_module("invalid-entry", "./entry.bzi", broken),
            true,
        );
        assert_eq!(
            rejected["data"]["diagnostics"],
            status["data"]["diagnostics"]
        );
        assert_eq!(rejected["data"]["diagnostics"][0]["file"], "entry.bzi");
        assert_eq!(rejected["data"]["diagnostics"][0]["line"], 2);
        assert_eq!(rejected["data"]["diagnostics"][0]["column"], 1);
        assert_eq!(rejected["head"], status["head"]);
        assert_eq!(fs::read_to_string(&entry).unwrap(), broken);

        let fixed = server.call(
            "edit",
            write_module("repair", "./entry.bzi", IMPORTING_ENTRY),
            false,
        );
        assert_eq!(fixed["committed"], true);
        assert_eq!(fs::read_to_string(&entry).unwrap(), IMPORTING_ENTRY);
        let status = server.call("query", json!({"action":"status"}), false);
        assert_eq!(status["head"], fixed["head"]);
        server.finish(0);
    }
}

#[test]
fn mcp_bzi_replacement_resolves_disk_imports_and_reports_exact_diagnostics() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("entry.bzi"), ENTRY).unwrap();
    fs::write(dir.join("helper.bzi"), HELPER).unwrap();
    let mut server = Server::start(dir, &["--init", "--recipe", "entry.bzi"]);
    server.init("2025-03-26");
    let replace = |id: &str, source: &str| {
        json!({"request_id":id, "expected_head":"force_latest",
        "ops":[{"op":"replace_recipe", "recipe":source}]})
    };
    let rejected = server.call("edit", replace("invalid", SKINNED_CARD), true);
    let diagnostic = &rejected["data"]["diagnostics"][0];
    assert_eq!(diagnostic["code"], "bzi.skinned_mesh_card", "{rejected}");
    assert_eq!(rejected["code"], diagnostic["code"]);
    assert_eq!(diagnostic["file"], "entry.bzi");
    assert_eq!(diagnostic["line"], 11);
    assert!(diagnostic["column"].as_u64().unwrap() > 1);
    assert_eq!(rejected["gate_failures"][0]["code"], diagnostic["code"]);
    let written = server.call("edit", replace("imports", IMPORTING_ENTRY), false);
    assert_eq!(written["committed"], true);
    assert_ne!(
        written["head"]["recipe_rev"],
        rejected["head"]["recipe_rev"]
    );
    assert_eq!(
        fs::read_to_string(dir.join("entry.bzi")).unwrap(),
        IMPORTING_ENTRY
    );

    let broken = "bzi 1\n@\n";
    fs::write(dir.join("entry.bzi"), broken).unwrap();
    let rejected_while_broken = server.call("edit", replace("invalid-live", SKINNED_CARD), true);
    assert_eq!(rejected_while_broken["data"]["diagnostics"][0], *diagnostic);
    assert_eq!(fs::read_to_string(dir.join("entry.bzi")).unwrap(), broken);
    let rescued = IMPORTING_ENTRY.replace("node {", "node { name: rescued,");
    let live = server.call("edit", replace("replace-live", &rescued), false);
    assert_eq!(live["committed"], true);
    assert_eq!(fs::read_to_string(dir.join("entry.bzi")).unwrap(), rescued);
    server.finish(0);
}

#[test]
fn mcp_query_and_build_render_the_same_shaded_pose() {
    let temp = tempfile::tempdir().unwrap();
    let mut server = Server::start(temp.path(), &["--init"]);
    server.init("2025-03-26");
    let recipe = concat!(
        "bzi 1\nbody = box(10mm, 20mm, 30mm)\n",
        "node { name: moving, source: body }\n",
        "animation { clip: travel, target: moving, timestamps: [0s, 1s], ",
        "values: { translation: [[0, 0, 0], [40mm, 0, 0]] } }\n",
    );
    server.call(
        "edit",
        json!({"request_id":"animated", "expected_head":"force_latest",
        "ops":[{"op":"replace_recipe", "recipe":recipe}]}),
        false,
    );

    let rest = server.call(
        "query",
        json!({"action":"render", "size":64, "shading":"matcap"}),
        false,
    );
    let posed = server.request(
        json!("pose"),
        "tools/call",
        json!({"name":"query", "arguments":{
            "action":"render", "shading":"matcap", "pose_at":0.5, "clip":"travel",
            "size":64, "layout":"single", "view":"iso", "no_grid":true, "no_overlay":true
        }}),
    );
    let receipt = tool_result(&posed, false);
    assert_eq!(receipt["data"]["shading"], "matcap");
    let min_x = |data: &Value| data["bounds"]["min_mm"][0].as_f64().unwrap();
    assert!((min_x(&receipt["data"]) - min_x(&rest["data"]) - 20.0).abs() < 1e-3);
    let image = &posed["result"]["content"][1];
    let png = STANDARD.decode(image["data"].as_str().unwrap()).unwrap();
    let image = baozi::scene::Image::new(baozi::scene::ImageData::Encoded {
        bytes: png.into(),
        media_type: Some("image/png".into()),
        uri: None,
    });
    let decoded =
        baozi::image_codec::decode_image_rgba8(&image, Default::default(), &Default::default())
            .unwrap();
    assert_eq!((decoded.width, decoded.height), (64, 64));

    let build = server.request(
        json!("build"),
        "tools/call",
        json!({"name":"build", "arguments":{
            "pose":{"kind":"at_time", "time_seconds":0.5, "clip":{"name":"travel"}},
            "renders":[{"filename":"pose.png", "shading":"matcap", "view":"iso", "size":64,
                 "show_grid":false, "show_overlay":false}]
        }}),
    );
    tool_result(&build, false);
    assert_eq!(build["result"]["content"][1], posed["result"]["content"][1]);
    server.finish(0);
}

#[test]
fn mcp_missing_recipe_names_the_requested_path() {
    let temp = tempfile::tempdir().unwrap();
    let missing = "missing/entry.bzi";
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(temp.path())
        .args(["mcp", "--session", "work", "--init", "--recipe", missing])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(missing), "{stderr}");
}

fn request(id: Value, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn notify(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

#[test]
fn batches_only_responses_and_drains_pending_work_at_eof() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start(dir.path(), &["--init"]);
    server.send(json!([request(
        json!("early"),
        "initialize",
        initialize_params("2025-03-26")
    )]));
    let rejected = server.receive();
    assert_eq!(rejected[0]["id"], "early");
    assert_eq!(rejected[0]["error"]["code"], -32600);
    server.init("2025-03-26");
    server.send(json!([]));
    assert_eq!(server.receive()["error"]["code"], -32600);
    server.send(json!([
        notify("ping", json!({})),
        notify("notifications/cancelled", json!({"requestId": "missing"})),
        notify("notifications/initialized", json!({})),
    ]));
    server.send(json!([
        request(
            json!("status"),
            "tools/call",
            json!({"name": "history", "arguments": {"action": "status"}})
        ),
        notify("unknown-notification", json!({})),
        request(json!(42), "ping", json!({})),
    ]));
    server.close_input();
    let mixed = server.receive();
    let mixed = mixed.as_array().unwrap();
    assert_eq!(mixed.len(), 2);
    assert_eq!(mixed[0]["id"], "status");
    assert_eq!(tool_result(&mixed[0], false)["head"]["commit_seq"], 0);
    assert_eq!(mixed[1]["id"], 42);
    assert_eq!(mixed[1]["result"], json!({}));
    server.expect_exit(0);
}

#[test]
fn reports_protocol_errors_and_echoes_raw_id_lexemes() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start(dir.path(), &["--init"]);
    assert_eq!(
        server.request(json!(1), "tools/call", json!({}))["error"]["code"],
        -32600
    );
    assert_eq!(
        server.request(json!(2), "initialize", json!(["2025-03-26"]))["error"]["code"],
        -32602
    );
    server.init("2025-03-26");
    for (input, error_code) in [
        ("{", -32700),
        (r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":1,"method":"absent"}"#, -32601),
        (
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"absent","arguments":{}}}"#,
            -32602,
        ),
        (
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"build","arguments":null}}"#,
            -32602,
        ),
        (
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"query","arguments":{"kind":"describe"}}}"#,
            -32602,
        ),
    ] {
        server.send_raw(input);
        assert_eq!(server.receive()["error"]["code"], error_code, "{input}");
    }
    for id in [r#""client\u002d1""#, "-0", "18446744073709551616"] {
        server.send_raw(&format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"ping"}}"#));
        let response = server.receive_raw();
        assert!(response.contains(&format!(r#""id":{id},"#)), "{response}");
    }
    server.finish(0);
}

#[track_caller]
fn cli(dir: &Path, args: &[&str], status: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn edit(id: &str, ops: Value) -> Value {
    json!({"request_id": id, "expected_head": "force_latest", "ops": ops})
}

fn block() -> Value {
    json!({
        "schema_version": 1,
        "defs": {"block": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"source":"block", "name":"body"}]
    })
}

fn apply_box(dir: &Path) -> Value {
    fs::write(dir.join("box.bzi"), block().to_string()).unwrap();
    cli(
        dir,
        &["session", "apply", "box.bzi", "--init", "--session", "work"],
        0,
    )
}

#[test]
fn cli_and_mcp_share_head_receipts_history_and_registry() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let applied = apply_box(dir);
    let mut server = Server::start(dir, &[]);
    server.init("2025-03-26");
    let status = server.call("history", json!({"action": "status"}), false);
    assert_eq!(status["head"], applied["head"]);

    let mut widened = server.call(
        "edit",
        edit(
            "width",
            json!([
                {"op": "patch_def_field", "name": "block", "path": "/size/0", "value": 1.5}
            ]),
        ),
        false,
    );
    let replay = cli(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--set",
            "defs.block./size/0=150cm",
            "--request-id",
            "width",
        ],
        0,
    );
    widened["replayed"] = json!(true);
    assert_eq!(widened, replay);
    let checkpoint = server.call("history", json!({
        "action": "checkpoint_create", "request_id": "save", "expected_head": "force_latest", "name": "wide",
    }), false);
    assert_eq!(checkpoint["head"]["commit_seq"], 3);
    let listed = server.call("history", json!({"action": "checkpoint_list"}), false);
    assert_eq!(
        cli(
            dir,
            &["session", "checkpoint", "--session", "work", "--list"],
            0
        ),
        listed
    );

    let crossing = json!([{"op": "upsert_root", "target": "append", "root": {
        "source": "block", "name": "crossing", "transform": {"translate": [0.8, 0.2, 0.1]},
    }}]);
    let mut contact = edit("intersection", crossing.clone());
    contact["verify"]["contact_config"] = json!({"enabled": true});
    let rejected = server.call("edit", contact, true);
    assert_eq!(rejected["head"], checkpoint["head"]);
    assert!(
        rejected["gate_failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|failure| failure["code"] == "contact.intersecting"),
        "{rejected}"
    );
    let rejected_by_cli = cli(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--ops-json",
            &crossing.to_string(),
            "--check-contacts",
        ],
        1,
    );
    assert_eq!(rejected_by_cli, rejected);

    server.call(
        "edit",
        edit(
            "wider",
            json!([
                {"op": "patch_def_field", "name": "block", "path": "/size/0", "value": 2}
            ]),
        ),
        false,
    );
    let rolled_back = server.call("history", json!({
        "action": "rollback", "request_id": "restore", "expected_head": "force_latest", "target": {"checkpoint": "wide"},
    }), false);
    assert_eq!(rolled_back["head"]["commit_seq"], 5);
    assert_eq!(
        rolled_back["head"]["recipe_rev"],
        widened["head"]["recipe_rev"]
    );
    assert_eq!(
        cli(dir, &["session", "status", "--session", "work"], 0)["head"],
        rolled_back["head"]
    );

    let build = server.call(
        "build",
        json!({"exports": [{"filename": "model.glb"}]}),
        false,
    );
    assert_eq!(build["head"], rolled_back["head"]);
    assert!(!dir.join("model.glb").exists());
    let delivered = cli(
        dir,
        &[
            "session",
            "build",
            "--session",
            "work",
            "--out",
            "model.glb",
        ],
        0,
    );
    for key in ["head", "artifacts", "build_key", "audit_profile_key"] {
        assert_eq!(build[key], delivered[key], "{key}");
    }
    let describe = server.call(
        "query",
        json!({"action": "describe", "op": "patch_def_field"}),
        false,
    );
    assert_eq!(
        cli(dir, &["describe", "patch_def_field"], 0),
        describe["data"]
    );
    let ops = json!([{"op": "set_name", "name": "Shared intent"}]);
    let mut cli_first = cli(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--ops-json",
            &ops.to_string(),
            "--request-id",
            "cli-first",
        ],
        0,
    );
    cli_first["replayed"] = json!(true);
    let intent = edit("cli-first", ops.clone());
    assert_eq!(server.call("edit", intent.clone(), false), cli_first);
    let mut lenient = intent.clone();
    lenient["verify"] = json!({"strict": false});
    assert_eq!(server.call("edit", lenient, false), cli_first);
    let mut strict = intent;
    strict["verify"] = json!({"strict": true});
    assert_eq!(
        server.call("edit", strict, true)["code"],
        "idempotency_conflict"
    );

    let mut export = edit("strict-export", ops.clone());
    export["verify"] = json!({"strict": true});
    export["import_policy"] = json!({"strict": true});
    export["outputs"]["exports"] = json!([{"filename": "strict.glb"}]);
    let mcp_rejection = server.call("edit", export, true);
    assert_eq!(mcp_rejection["gate_failures"][0]["code"], "export_failed");
    let cli_rejection = cli(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--ops-json",
            &ops.to_string(),
            "--out",
            "strict.glb",
            "--strict",
            "--request-id",
            "strict-export",
        ],
        1,
    );
    assert_eq!(cli_rejection, mcp_rejection);
    assert!(!dir.join("strict.glb").exists());
    server.finish(0);
}

#[test]
fn ingests_inline_multifile_gltf_and_reads_chunked_artifacts_without_external_roots() {
    use baozi::import::util::uri::{DataUri, decode_data_uri};

    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start(dir.path(), &["--init"]);
    server.init("2024-11-05");
    let (gltf, bin) = assets::triangle();
    let mut import = edit(
        "inline",
        json!([{"op":"replace_recipe", "recipe":assets::external_recipe()}]),
    );
    import["asset_ingest"] = json!({"files": {"mesh.gltf": gltf, "mesh.bin": bin}});
    let applied = server.call("edit", import, false);
    assert_eq!(applied["committed"], true);
    let build = server.call(
        "build",
        json!({"exports": [{"filename": "triangle.glb"}]}),
        false,
    );
    assert_eq!(build["build_key"], applied["build_key"]);
    let artifact = &build["artifacts"][0];
    let mut bytes = Vec::new();
    loop {
        let read = server.call(
            "query",
            json!({
                "action": "read_artifact", "store_instance_id": artifact["store_instance_id"],
                "artifact_id": artifact["artifact_id"], "offset": bytes.len(), "max_bytes": 113,
            }),
            false,
        );
        let chunk = &read["artifact_chunk"];
        assert_eq!(chunk["offset"], bytes.len());
        assert_eq!(chunk["total_bytes"], artifact["byte_len"]);
        assert_eq!(chunk["sha256"], artifact["sha256"]);
        let payload = DataUri {
            metadata: "",
            is_base64: true,
            payload: chunk["data_base64"].as_str().unwrap(),
        };
        let decoded = decode_data_uri(&payload, 113, baozi::ImportMode::Strict).unwrap();
        assert!(!decoded.is_empty());
        bytes.extend(decoded);
        if chunk["eof"] == true {
            break;
        }
    }
    assert_eq!(bytes.len() as u64, artifact["byte_len"].as_u64().unwrap());
    assert!(bytes.len() > 113 && bytes.starts_with(b"glTF"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    server.finish(0);
}

#[test]
fn read_only_and_native_output_roots_are_enforced() {
    let dir = tempfile::tempdir().unwrap();
    let canonical = dir.path().canonicalize().unwrap();
    let dir = canonical.as_path();
    let applied = apply_box(dir);
    let invalid = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(["mcp", "--session", "unknown", "--init", "--read-only"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());
    assert!(!dir.join("unknown").exists());

    let mut server = Server::start(dir, &["--read-only"]);
    server.init("2025-03-26");
    let status = server.call("history", json!({"action": "status"}), false);
    assert_eq!(status["head"], applied["head"]);
    let denied = server.call(
        "edit",
        edit("deny", json!([{"op": "set_name", "name": "Denied"}])),
        true,
    );
    assert_eq!(denied["code"], "read_only");
    let denied = server.call(
        "build",
        json!({"exports": [{"filename": "model.glb"}]}),
        true,
    );
    assert_eq!(denied["code"], "read_only");
    assert_eq!(fs::read_dir(dir.join("work/pins")).unwrap().count(), 0);
    server.finish(0);

    let deliver = |output_dir: &Path| {
        json!({
            "exports": [{"filename": "model.glb"}], "materialize": {"output_dir": output_dir, "overwrite": true},
        })
    };
    let grant = dir.join("exports");
    fs::create_dir(&grant).unwrap();
    let mut server = Server::start(dir, &[]);
    server.init("2025-03-26");
    let denied = server.call("build", deliver(&grant), true);
    assert_eq!(denied["code"], "path_excluded");
    let mut native = edit(
        "no-native-root",
        json!([{"op": "replace_recipe", "recipe": assets::external_recipe()}]),
    );
    native["asset_ingest"] = json!({"asset_root": "exports"});
    let denied = server.call("edit", native, true);
    assert_eq!(denied["code"], "path_excluded");
    server.finish(0);

    let mut server = Server::start(dir, &["--export-root", "exports"]);
    server.init("2025-03-26");
    let denied = server.call("build", deliver(dir), true);
    assert_eq!(denied["code"], "path_excluded");
    assert!(!dir.join("model.glb").exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir, grant.join("link")).unwrap();
        let denied = server.call("build", deliver(&grant.join("link")), true);
        assert_eq!(denied["code"], "path_excluded");
    }
    let result = server.call("build", deliver(&grant), false);
    assert_eq!(result["materialization"]["status"], "complete");
    assert!(grant.join("model.glb").is_file());
    server.finish(0);

    let mut server = Server::start(dir, &["--export-root", "."]);
    server.init("2025-03-26");
    let denied = server.call("build", deliver(&dir.join("work")), true);
    assert_eq!(denied["code"], "path_excluded");
    assert!(!dir.join("work/model.glb").exists());
    server.finish(0);
}

#[test]
fn oversized_frames_are_drained_to_newline_or_eof() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start(dir.path(), &["--init", "--max-message-bytes", "512"]);
    server.init("2025-03-26");
    let oversized = "x".repeat(96 * 1024);
    server.send_raw(&oversized);
    assert_eq!(server.receive()["error"]["code"], -32600);
    assert_eq!(
        server.request(json!("alive"), "ping", json!({}))["result"],
        json!({})
    );
    assert!(server.request(json!("tools"), "tools/list", json!({}))["result"]["tools"].is_array());
    server
        .input
        .as_mut()
        .unwrap()
        .write_all(oversized.as_bytes())
        .unwrap();
    server.close_input();
    assert_eq!(server.receive()["error"]["code"], -32600);
    server.expect_exit(0);
}

#[path = "support/m5_mcp_remediation.rs"]
mod remediation;

#[cfg(unix)]
#[path = "support/m5_mcp_control.rs"]
mod control;
