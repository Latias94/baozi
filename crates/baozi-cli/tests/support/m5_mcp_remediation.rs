use std::fs;
use std::process::Command;

use serde_json::{Value, json};

use super::{Server, apply_box, assets, cli, edit, initialize_params, notify, request};

#[test]
fn initialization_requires_complete_params_and_the_ready_notification() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start(dir.path(), &["--init"]);
    let valid = initialize_params("2025-03-26");
    for field in ["protocolVersion", "capabilities", "clientInfo"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(
            server.request(json!(field), "initialize", missing)["error"]["code"],
            -32602
        );
        let mut wrong = valid.clone();
        wrong[field] = json!([]);
        assert_eq!(
            server.request(json!(field), "initialize", wrong)["error"]["code"],
            -32602
        );
    }
    for client in [
        json!({"name": "test"}),
        json!({"version": "1"}),
        json!({"name": 1, "version": "1"}),
        json!({"name": "test", "version": false}),
        json!(["test", "1"]),
    ] {
        let mut wrong = valid.clone();
        wrong["clientInfo"] = client;
        assert_eq!(
            server.request(json!("bad-client"), "initialize", wrong)["error"]["code"],
            -32602
        );
    }
    let assert_unready = |server: &mut Server| {
        for method in ["tools/list", "tools/call"] {
            assert_eq!(
                server.request(json!(method), method, json!({}))["error"]["code"],
                -32600
            );
        }
        assert_eq!(
            server.request(json!("ping"), "ping", json!({}))["result"],
            json!({})
        );
    };
    // A notification sent before initialize cannot advance the handshake.
    server.send(notify("notifications/initialized", json!({})));
    assert_unready(&mut server);
    assert_eq!(
        server.request(json!("init"), "initialize", valid.clone())["result"]["protocolVersion"],
        "2025-03-26"
    );
    assert_unready(&mut server);
    assert_eq!(
        server.request(json!("again"), "initialize", valid.clone())["error"]["code"],
        -32600
    );
    for params in [Value::Null, json!([]), json!("ready")] {
        server.send(notify("notifications/initialized", params));
        assert_unready(&mut server);
    }
    server.send(notify("notifications/initialized", json!({})));
    assert!(server.request(json!("ready"), "tools/list", json!({}))["result"]["tools"].is_array());
    assert_eq!(
        server.request(json!("again"), "initialize", valid)["error"]["code"],
        -32600
    );
    server.finish(0);
}

#[test]
fn negotiated_protocol_controls_batch_admission() {
    let dir = tempfile::tempdir().unwrap();
    for version in ["2024-11-05", "2025-03-26"] {
        let mut server = Server::start(dir.path(), &["--init"]);
        server.init(version);
        let ping = request(json!("ping"), "ping", json!({}));
        server.send(json!([ping]));
        let result = server.receive();
        if version == "2024-11-05" {
            assert_eq!(result["error"]["code"], -32600);
            assert_eq!(result["id"], Value::Null);
        } else {
            assert_eq!(result[0]["id"], "ping");
            assert_eq!(result[0]["result"], json!({}));
        }
        server.finish(0);
    }
}

#[test]
fn malformed_envelopes_echo_valid_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start(dir.path(), &["--init"]);
    for (input, id) in [
        (
            r#"{"jsonrpc":"2.0","id":"missing-method"}"#,
            json!("missing-method"),
        ),
        (r#"{"jsonrpc":"2.0","id":12,"method":false}"#, json!(12)),
        (r#"{"id":13,"method":"ping"}"#, json!(13)),
        (
            r#"{"jsonrpc":"2.0","method":"ping","method":null,"id":14}"#,
            json!(14),
        ),
        (
            r#"{"jsonrpc":"2.0","id":15,"id":16,"method":"ping"}"#,
            Value::Null,
        ),
        (
            r#"{"jsonrpc":2.0,"id":"bad-version","method":"ping"}"#,
            json!("bad-version"),
        ),
        (
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            Value::Null,
        ),
        (r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#, Value::Null),
        (r#"{"jsonrpc":"2.0","id":[],"method":"ping"}"#, Value::Null),
    ] {
        server.send_raw(input);
        let response = server.receive();
        assert_eq!(response["error"]["code"], -32600, "{input}");
        assert_eq!(response["id"], id, "{input}");
    }
    server.finish(0);
}

#[test]
fn oversized_batch_is_rejected_before_admitting_any_edit() {
    let dir = tempfile::tempdir().unwrap();
    let original = apply_box(dir.path());
    let mut server = Server::start(dir.path(), &[]);
    server.init("2025-03-26");
    let call = request(
        json!("edit"),
        "tools/call",
        json!({
            "name": "edit", "arguments": edit("oversized", json!([{"op": "set_name", "name": "Candidate"}]))
        }),
    );
    let mut batch = vec![call.clone()];
    batch.extend((0..32).map(|id| request(json!(id), "ping", json!({}))));
    server.send(json!(batch));
    let response = server.receive();
    assert_eq!(response["error"]["code"], -32600);
    assert_eq!(
        cli(dir.path(), &["session", "status", "--session", "work"], 0)["head"],
        original["head"]
    );
    // The rejected batch must not reserve its RPC ID or its mutation's idempotency key.
    server.send(call);
    assert_eq!(
        super::tool_result(&server.receive(), false)["head"]["commit_seq"],
        2
    );
    server.finish(0);
}

#[test]
fn batch_response_budget_retains_every_response_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start(dir.path(), &["--init", "--max-message-bytes", "16384"]);
    server.init("2025-03-26");
    // A single tools/list is valid, including when its response exceeds a small input limit.
    assert!(server.request(json!("single"), "tools/list", json!({}))["result"]["tools"].is_array());
    let batch = (0..32)
        .map(|id| request(json!(id), "tools/list", json!({})))
        .collect::<Vec<_>>();
    server.send(json!(batch));
    let raw = server.receive_raw();
    assert!(raw.len() <= 64 * 1024, "{} bytes", raw.len());
    let replies: Vec<Value> = serde_json::from_str(&raw).unwrap();
    assert_eq!(replies.len(), 32);
    let mut successful = 0;
    let mut limited = 0;
    for (id, response) in replies.into_iter().enumerate() {
        assert_eq!(response["id"], id);
        if response["result"]["tools"].is_array() {
            successful += 1;
        } else {
            assert_eq!(response["error"]["code"], -32603);
            assert!(
                response["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("batch response")
            );
            limited += 1;
        }
    }
    assert!(successful > 0 && limited > 0);
    assert!(server.request(json!("after"), "tools/list", json!({}))["result"]["tools"].is_array());
    server.finish(0);
}

#[test]
fn roots_must_exist_as_directories_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("file"), b"ordinary file").unwrap();
    for flag in ["--asset-root", "--export-root"] {
        for path in ["file", "missing"] {
            let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
                .current_dir(dir.path())
                .args(["mcp", "--session", "work", "--init", flag, path])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("path_excluded"));
            assert!(!dir.path().join("work").exists());
        }
    }
}

#[test]
#[cfg(unix)]
fn symlinks_in_authorized_root_components_are_rejected_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("actual/child")).unwrap();
    std::os::unix::fs::symlink("actual", dir.path().join("link")).unwrap();
    for flag in ["--asset-root", "--export-root"] {
        for path in ["link", "link/child"] {
            let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
                .current_dir(dir.path())
                .args(["mcp", "--session", "work", "--init", flag, path])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("path_excluded"));
            assert!(!dir.path().join("work").exists());
        }
    }
}

#[test]
fn authorized_root_identity_is_checked_again_before_use() {
    let temp = tempfile::tempdir().unwrap();
    let canonical = temp.path().canonicalize().unwrap();
    let dir = canonical.as_path();
    let original = apply_box(dir);
    for name in ["assets", "exports"] {
        fs::create_dir(dir.join(name)).unwrap();
    }
    let mut server = Server::start(dir, &["--asset-root", "assets", "--export-root", "exports"]);
    server.init("2025-03-26");
    fs::rename(dir.join("exports"), dir.join("old-exports")).unwrap();
    fs::create_dir(dir.join("exports")).unwrap();
    let denied = server.call(
        "build",
        json!({
            "exports": [{"filename": "model.glb"}],
            "materialize": {"output_dir": "exports"},
        }),
        true,
    );
    assert_eq!(denied["code"], "path_excluded");
    assert!(!dir.join("exports/model.glb").exists());
    fs::rename(dir.join("assets"), dir.join("old-assets")).unwrap();
    fs::create_dir(dir.join("assets")).unwrap();
    let (gltf, bin) = assets::triangle();
    fs::write(dir.join("assets/mesh.gltf"), &gltf).unwrap();
    fs::write(dir.join("assets/mesh.bin"), &bin).unwrap();
    let mut arguments = edit(
        "new-model",
        json!([{"op": "replace_recipe", "recipe": assets::external_recipe()}]),
    );
    arguments["asset_ingest"] = json!({"asset_root": "assets"});
    let denied = server.call("edit", arguments.clone(), true);
    assert_eq!(denied["code"], "path_excluded");
    assert_eq!(
        server.call("history", json!({"action": "status"}), false)["head"],
        original["head"]
    );
    arguments["asset_ingest"] = json!({"files": {"mesh.gltf": gltf, "mesh.bin": bin}});
    let inline = server.call("edit", arguments, false);
    assert_eq!(inline["head"]["commit_seq"], 2);
    server.finish(0);
}

#[test]
fn oversized_batch_keeps_the_committed_edit_receipt() {
    let dir = tempfile::tempdir().unwrap();
    apply_box(dir.path());
    let mut server = Server::start(dir.path(), &["--max-message-bytes", "65536"]);
    server.init("2025-03-26");
    let key = "quoted\"\\\n";
    let mut args = edit(key, json!([{"op":"set_name","name":"committed"}]));
    // Escaping the receipt text inside the MCP envelope exceeds the input limit.
    args["message"] = json!("\\".repeat(20000));
    server.send(json!([
        request(json!(1), "tools/list", json!({})),
        request(
            json!(2),
            "tools/call",
            json!({"name":"edit","arguments":args})
        )
    ]));
    let raw = server.receive_raw();
    assert!(raw.len() <= 65536);
    let batch: Value = serde_json::from_str(&raw).unwrap();
    let receipt = super::tool_result(&batch[1], false);
    assert_eq!(receipt["committed"], true);
    assert_eq!(receipt["request_id"], key);
    assert_eq!(receipt["head"]["commit_seq"], 2);
    assert_eq!(
        cli(dir.path(), &["session", "status", "--session", "work"], 0)["head"],
        receipt["head"]
    );
    server.finish(0);
}
