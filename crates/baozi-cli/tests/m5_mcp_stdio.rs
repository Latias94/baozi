#![forbid(unsafe_code)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

#[path = "support/m5_assets.rs"]
mod assets;

struct Server {
    child: Child,
    input: Option<ChildStdin>,
    frames: Receiver<String>,
}

impl Server {
    fn start(dir: &Path, flags: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(dir)
            .args(["mcp", "--session", "work"])
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (sender, frames) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            frames,
        }
    }

    fn send_raw(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(line.as_bytes()).unwrap();
        input.write_all(b"\n").unwrap();
        input.flush().unwrap();
    }

    fn send(&mut self, value: Value) {
        self.send_raw(&value.to_string());
    }

    fn receive(&self) -> Value {
        serde_json::from_str(&self.receive_raw()).unwrap()
    }

    fn receive_raw(&self) -> String {
        self.frames.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn request(&mut self, id: Value, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let response = self.receive();
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id);
        response
    }

    fn init(&mut self, version: &str) -> Value {
        let reply = self.request(json!("init"), "initialize", initialize_params(version));
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        reply["result"].clone()
    }

    fn finish(mut self, code: i32) {
        self.close_input();
        self.expect_exit(code);
    }

    fn close_input(&mut self) {
        drop(self.input.take());
    }

    fn expect_exit(&mut self, code: i32) {
        assert_eq!(
            self.frames.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(self.child.wait().unwrap().code(), Some(code));
    }

    #[track_caller]
    fn call(&mut self, tool: &str, args: Value, is_error: bool) -> Value {
        let response = self.request(
            json!("call"),
            "tools/call",
            json!({"name": tool, "arguments": args}),
        );
        tool_result(&response, is_error)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
        let tools = server.request(json!(2), "tools/list", json!({}));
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
        assert!(serde_json::to_vec(tools).unwrap().len() < 5500);
        assert_eq!(
            server.call("history", json!({"action": "status"}), false)["head"]["commit_seq"],
            0
        );
        server.finish(0);
    }
}

#[track_caller]
fn tool_result(response: &Value, is_error: bool) -> Value {
    let result = &response["result"];
    assert_eq!(result["isError"], is_error, "{response}");
    let content = result["content"].as_array().unwrap();
    assert_eq!(content.len(), 1);
    assert_eq!(content[0]["type"], "text");
    let text = content[0]["text"].as_str().unwrap();
    assert!(!text.contains('\n'));
    serde_json::from_str(text).unwrap()
}

fn request(id: Value, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn initialize_params(version: &str) -> Value {
    json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}})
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
    cli(dir, &["apply", "box.bzi", "--init", "--session", "work"], 0)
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
        cli(dir, &["checkpoint", "--session", "work", "--list"], 0),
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
    let mut lenient = intent;
    lenient["verify"] = json!({"strict": false});
    assert_eq!(
        server.call("edit", lenient, true)["code"],
        "idempotency_conflict"
    );

    let mut export = edit("strict-export", ops.clone());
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
