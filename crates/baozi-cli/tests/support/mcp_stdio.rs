use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

#[path = "../../src/sha256.rs"]
mod sha256;
#[allow(unused_imports)]
pub(super) use sha256::hex as sha256_hex;

pub(super) struct Server {
    pub(super) child: Child,
    pub(super) input: Option<ChildStdin>,
    frames: Receiver<String>,
}

impl Server {
    pub(super) fn start(dir: &Path, flags: &[&str]) -> Self {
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
            let mut stdout = BufReader::new(stdout);
            loop {
                let mut frame = String::new();
                if stdout.read_line(&mut frame).unwrap() == 0 || sender.send(frame).is_err() {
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

    pub(super) fn send_raw(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(line.as_bytes()).unwrap();
        input.write_all(b"\n").unwrap();
        input.flush().unwrap();
    }

    pub(super) fn send(&mut self, value: Value) {
        self.send_raw(&value.to_string());
    }

    pub(super) fn receive(&self) -> Value {
        serde_json::from_str(&self.receive_raw()).unwrap()
    }

    pub(super) fn receive_raw(&self) -> String {
        let mut frame = self.receive_frame();
        let line_len = frame.lines().next().map_or(0, str::len);
        frame.truncate(line_len);
        frame
    }

    fn receive_frame(&self) -> String {
        self.frames.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    pub(super) fn request(&mut self, id: Value, method: &str, params: Value) -> Value {
        self.request_with(id, method, params, Self::receive)
    }

    pub(super) fn list_tools(&mut self, id: Value, version: &str) -> Value {
        self.request_with(id, "tools/list", json!({}), |server| {
            let frame = server.receive_frame();
            assert!(frame.ends_with('\n'), "unterminated tools/list response");
            assert!(
                frame.len() <= 6_144,
                "{version} tools/list used {} bytes",
                frame.len()
            );
            let response: Value = serde_json::from_str(&frame).unwrap();
            let tools = response["result"]["tools"].as_array().unwrap();
            let expected = [
                ("edit", Value::Null),
                (
                    "history",
                    json!([
                        "status",
                        "log",
                        "checkpoint_create",
                        "checkpoint_list",
                        "checkpoint_delete",
                        "undo",
                        "redo",
                        "rollback"
                    ]),
                ),
                (
                    "query",
                    json!([
                        "describe",
                        "summary",
                        "status",
                        "inspect",
                        "lint",
                        "validate",
                        "diff",
                        "read_artifact",
                        "render"
                    ]),
                ),
                ("build", json!(["build", "materialize"])),
            ];
            assert_eq!(tools.len(), expected.len());
            for (tool, (name, actions)) in tools.iter().zip(expected) {
                assert_eq!(tool["name"], name);
                assert_eq!(tool["inputSchema"]["properties"]["action"]["enum"], actions);
            }
            response
        })
    }

    fn request_with(
        &mut self,
        id: Value,
        method: &str,
        params: Value,
        receive: impl FnOnce(&Self) -> Value,
    ) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let response = receive(self);
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id);
        response
    }

    pub(super) fn init(&mut self, version: &str) -> Value {
        let reply = self.request(json!("init"), "initialize", initialize_params(version));
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        reply["result"].clone()
    }

    pub(super) fn finish(mut self, code: i32) {
        self.close_input();
        self.expect_exit(code);
    }

    pub(super) fn close_input(&mut self) {
        drop(self.input.take());
    }

    pub(super) fn expect_exit(&mut self, code: i32) {
        assert_eq!(
            self.frames.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(self.child.wait().unwrap().code(), Some(code));
    }

    #[track_caller]
    pub(super) fn call(&mut self, tool: &str, args: Value, is_error: bool) -> Value {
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

#[track_caller]
pub(super) fn tool_result(response: &Value, is_error: bool) -> Value {
    let result = &response["result"];
    assert_eq!(result["isError"], is_error, "{response}");
    let content = result["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "text");
    if is_error {
        assert_eq!(content.len(), 1);
    }
    assert!(
        content[1..]
            .iter()
            .all(|item| item["type"] == "image" && item["mimeType"] == "image/png")
    );
    let text = content[0]["text"].as_str().unwrap();
    assert!(!text.contains('\n'));
    serde_json::from_str(text).unwrap()
}

pub(super) fn initialize_params(version: &str) -> Value {
    json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}})
}
