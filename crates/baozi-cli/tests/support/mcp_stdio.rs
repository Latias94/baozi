use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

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
        self.frames.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    pub(super) fn request(&mut self, id: Value, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let response = self.receive();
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
    assert_eq!(content.len(), 1);
    assert_eq!(content[0]["type"], "text");
    let text = content[0]["text"].as_str().unwrap();
    assert!(!text.contains('\n'));
    serde_json::from_str(text).unwrap()
}

pub(super) fn initialize_params(version: &str) -> Value {
    json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}})
}
