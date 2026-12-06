use std::fs::{self, File};
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{Server, apply_box, cli, edit, request, tool_result};

fn object_count(root: &Path) -> usize {
    fs::read_dir(root.join("objects"))
        .unwrap()
        .map(|entry| fs::read_dir(entry.unwrap().path()).unwrap().count())
        .sum()
}

#[test]
fn ping_and_cancel_reach_the_reader_while_an_edit_is_waiting_to_commit() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let original = apply_box(dir);
    let root = dir.join("work");
    let mut server = Server::start(dir, &[]);
    server.init("2025-03-26");
    let lock = File::open(root.join("COMMIT.lock")).unwrap();
    lock.lock_shared().unwrap();
    let count = object_count(&root);
    server.send(request(json!("blocked"), "tools/call", json!({
        "name": "edit", "arguments": edit("blocked", json!([{"op": "set_name", "name": "Candidate"}])),
    })));
    let deadline = Instant::now() + Duration::from_secs(5);
    while object_count(&root) <= count {
        assert!(
            Instant::now() < deadline,
            "edit did not stage its candidate"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        server.request(json!("live"), "ping", json!({}))["result"],
        json!({})
    );
    server.send_raw(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"\u0062locked"}}"#);
    let response = server.receive();
    assert_eq!(response["id"], "blocked");
    let cancelled = tool_result(&response, true);
    assert_eq!(cancelled["code"], "cancelled");
    assert_eq!(cancelled["committed"], false);
    assert_eq!(cancelled["head"], original["head"]);
    drop(lock);
    assert_eq!(
        cli(dir, &["session", "status", "--session", "work"], 0)["head"],
        original["head"]
    );
    server.finish(0);
}

#[test]
fn sigint_exits_even_when_the_client_leaves_stdin_open() {
    let temporary = tempfile::tempdir().unwrap();
    let mut server = Server::start(temporary.path(), &["--init"]);
    server.init("2024-11-05");
    assert!(
        Command::new("kill")
            .args(["-INT", &server.child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    server.expect_exit(130);
}
