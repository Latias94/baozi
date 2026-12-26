use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Server, apply_box, cli, edit, initialize_params, notify, request, tool_result};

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

fn edit_call(id: &str) -> Value {
    request(
        json!(id),
        "tools/call",
        json!({
            "name": "edit", "arguments": edit(id, json!([{"op": "set_name", "name": id}])),
        }),
    )
}

#[test]
fn pending_job_budget_is_checked_before_registering_a_batch() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    apply_box(dir);
    let mut server = Server::start(dir, &[]);
    server.init("2025-03-26");
    let root = dir.join("work");
    let lock = File::open(root.join("COMMIT.lock")).unwrap();
    lock.lock_shared().unwrap();
    let count = object_count(&root);
    server.send(edit_call("blocked"));
    wait_for(|| object_count(&root) > count);

    let mut batch = vec![edit_call("candidate")];
    batch.extend((0..31).map(|id| request(json!(id), "tools/list", json!({}))));
    server.send(json!(batch));
    assert_eq!(server.receive()["error"]["code"], -32600);
    server.send(notify(
        "notifications/cancelled",
        json!({"requestId": "blocked"}),
    ));
    let cancelled = server.receive();
    assert_eq!(tool_result(&cancelled, true)["code"], "cancelled");
    drop(lock);
    server.send(edit_call("candidate"));
    assert_eq!(
        tool_result(&server.receive(), false)["head"]["commit_seq"],
        2
    );
    server.finish(0);
}

// Keep the actual stdout pipe open, but stop draining it after initialization. The
// reader can subsequently be resumed or closed without involving the server.
struct PausedClient {
    child: Child,
    input: Option<ChildStdin>,
    output: Option<BufReader<ChildStdout>>,
}

// More than the writer channel can hold while its first frame is blocked.
const CONTROL_REPLIES: u32 = 24;

impl PausedClient {
    fn start(dir: &Path) -> Self {
        Self::start_with(dir, &[])
    }

    fn start_with(dir: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(dir)
            .args(["mcp", "--session", "work"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = child.stdout.take().map(BufReader::new);
        let mut client = Self {
            child,
            input,
            output,
        };
        client.send(request(
            json!("init"),
            "initialize",
            initialize_params("2025-03-26"),
        ));
        assert_eq!(client.receive()["result"]["protocolVersion"], "2025-03-26");
        client.send(notify("notifications/initialized", json!({})));
        client
    }

    fn send(&mut self, frame: Value) {
        writeln!(self.input.as_mut().unwrap(), "{frame}").unwrap();
    }

    fn read<T: Send + 'static>(
        &mut self,
        operation: impl FnOnce(&mut BufReader<ChildStdout>) -> T + Send + 'static,
    ) -> T {
        let mut output = self.output.take().unwrap();
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let value = operation(&mut output);
            let _ = sender.send((output, value));
        });
        let (output, value) = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        self.output = Some(output);
        value
    }

    fn receive(&mut self) -> Value {
        serde_json::from_str(&self.line()).unwrap()
    }

    fn line(&mut self) -> String {
        self.read(|output| {
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            line
        })
    }

    fn begin_large_reply(&mut self) {
        // The full registry is a normal, comparatively large query result. A bounded
        // batch supplies enough bytes to exercise a paused OS pipe.
        self.send(json!(
            (0..16)
                .map(|id| request(
                    json!(id),
                    "tools/call",
                    json!({
                        "name": "query", "arguments": {"action": "describe"},
                    })
                ))
                .collect::<Vec<_>>()
        ));
        self.read_first_byte(b'[');
    }

    fn read_first_byte(&mut self, expected: u8) {
        let first = self.read(|output| {
            let mut first = [0];
            output.read_exact(&mut first).unwrap();
            first[0]
        });
        assert_eq!(first, expected);
    }

    fn queue_pings(&mut self) {
        for id in 0..CONTROL_REPLIES {
            self.send(request(json!(id), "ping", json!({})));
        }
    }

    fn await_input_progress(&mut self) {
        // An inert notification larger than a pipe buffer establishes progress
        // past the preceding frames without reading any stdout.
        let mut input = self.input.take().unwrap();
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let progress = notify("test/progress", json!({"padding": " ".repeat(256 * 1024)}));
            if writeln!(input, "{progress}").is_ok() {
                let _ = sender.send(input);
            }
        });
        self.input = Some(receiver.recv_timeout(Duration::from_secs(5)).unwrap());
    }

    fn expect_exit(&mut self, code: i32) {
        wait_for(|| self.child.try_wait().unwrap().is_some());
        assert_eq!(self.child.wait().unwrap().code(), Some(code));
    }
}

impl Drop for PausedClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for MCP progress"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn interrupt(child: &Child) {
    assert!(
        Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn sigint_exits_with_paused_stdout_and_open_stdin() {
    let temp = tempfile::tempdir().unwrap();
    apply_box(temp.path());
    let mut client = PausedClient::start(temp.path());
    client.begin_large_reply();
    client.queue_pings();
    client.await_input_progress();
    interrupt(&client.child);
    client.expect_exit(130);
}

#[test]
fn cancellation_is_consumed_with_a_full_stdout_queue() {
    let temp = tempfile::tempdir().unwrap();
    let original = apply_box(temp.path());
    let mut client = PausedClient::start(temp.path());
    let root = temp.path().join("work");
    let lock = File::open(root.join("COMMIT.lock")).unwrap();
    lock.lock_shared().unwrap();
    let count = object_count(&root);
    client.send(edit_call("in-flight"));
    wait_for(|| object_count(&root) > count);

    // A large immediate reply blocks the writer while the edit waits for COMMIT.
    let large_id = "p".repeat(1024 * 1024);
    client.send(request(json!(&large_id), "ping", json!({})));
    client.read_first_byte(b'{');
    client.send(edit_call("queued"));
    client.queue_pings();
    for id in ["in-flight", "queued"] {
        client.send(notify("notifications/cancelled", json!({"requestId": id})));
    }
    client.await_input_progress();
    let large: Value = serde_json::from_str(&format!("{{{}", client.line())).unwrap();
    assert_eq!(large["id"], large_id);
    let mut pings = Vec::new();
    let mut cancelled = Vec::new();
    for _ in 0..CONTROL_REPLIES + 2 {
        let response = client.receive();
        if let Some(id) = response["id"].as_str() {
            assert_eq!(tool_result(&response, true)["code"], "cancelled");
            cancelled.push(id.to_owned());
        } else {
            pings.push(response["id"].as_u64().unwrap());
            assert_eq!(response["result"], json!({}));
        }
    }
    assert_eq!(cancelled, ["in-flight", "queued"]);
    assert_eq!(pings, (0..u64::from(CONTROL_REPLIES)).collect::<Vec<_>>());
    drop(client.input.take());
    client.expect_exit(0);
    drop(lock);
    assert_eq!(
        cli(temp.path(), &["session", "status", "--session", "work"], 0)["head"],
        original["head"]
    );
}

#[test]
fn closing_a_blocked_stdout_pipe_drops_queued_edits() {
    let temp = tempfile::tempdir().unwrap();
    let original = apply_box(temp.path());
    let mut client = PausedClient::start(temp.path());
    client.begin_large_reply();
    client.send(edit_call("queued-1"));
    client.send(edit_call("queued-2"));
    client.await_input_progress();
    drop(client.output.take());
    client.expect_exit(1);
    assert_eq!(
        cli(temp.path(), &["session", "status", "--session", "work"], 0)["head"],
        original["head"]
    );
}

#[test]
fn broken_stdout_stops_blocked_and_queued_edits() {
    let temp = tempfile::tempdir().unwrap();
    let original = apply_box(temp.path());
    let root = temp.path().join("work");
    let mut client = PausedClient::start(temp.path());
    let lock = File::open(root.join("COMMIT.lock")).unwrap();
    lock.lock_shared().unwrap();
    let count = object_count(&root);
    client.send(edit_call("blocked"));
    wait_for(|| object_count(&root) > count);
    client.send(edit_call("queued"));
    drop(client.output.take());
    // An immediate response discovers the closed output while the worker is still
    // waiting at the commit boundary. It must cancel both accepted operations.
    client.send(request(json!("ping"), "ping", json!({})));
    client.expect_exit(1);
    drop(lock);
    assert_eq!(
        cli(temp.path(), &["session", "status", "--session", "work"], 0)["head"],
        original["head"]
    );
}

#[test]
fn sigint_cancels_store_open_while_maintenance_is_locked() {
    let temp = tempfile::tempdir().unwrap();
    apply_box(temp.path());
    let lock = File::options()
        .read(true)
        .write(true)
        .open(temp.path().join("work/MAINT.lock"))
        .unwrap();
    lock.lock().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(temp.path())
        .args(["mcp", "--session", "work"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Give the subprocess time to install the signal handler and start the lock wait.
    thread::sleep(Duration::from_millis(250));
    assert!(child.try_wait().unwrap().is_none());
    interrupt(&child);
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("MCP startup did not cancel its lock wait");
        }
        thread::sleep(Duration::from_millis(5));
    }
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.code(), Some(130));
    assert!(String::from_utf8_lossy(&result.stderr).contains("cancelled"));
    assert!(result.stdout.is_empty());
}

#[test]
fn eof_interrupts_stalled_stdout_without_starting_queued_edits() {
    let temp = tempfile::tempdir().unwrap();
    let original = apply_box(temp.path());
    let mut client = PausedClient::start_with(temp.path(), &["--drain-timeout-ms", "100"]);
    client.begin_large_reply();
    client.send(edit_call("never-started"));
    client.input.take();
    client.expect_exit(130);
    assert_eq!(
        cli(temp.path(), &["session", "status", "--session", "work"], 0)["head"],
        original["head"]
    );
}
