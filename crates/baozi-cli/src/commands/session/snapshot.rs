//! Open and report dry runs without publishing session state or outputs.

use std::path::Path;

use baozi::session::{MemoryStore, SessionControl, SessionError};
use serde_json::{Value, json};

use crate::session_support::{checked_directory, needs_init, open_store};

use super::{CliSession, Reply};

pub(super) fn open(
    path: &Path,
    init: bool,
    mut control: SessionControl,
) -> Result<CliSession, SessionError> {
    if init {
        let root = checked_directory(path, true)?;
        if needs_init(&root)? {
            control.check()?;
            control.input_paths.push(root.clone());
            return Ok(CliSession::new(MemoryStore::new(), control, root, true));
        }
    }
    let store = open_store(path, false, true, &control)?;
    let root = store.root().to_owned();
    Ok(CliSession::new(store, control, root, true))
}

pub(super) fn report(mut reply: Reply) -> Reply {
    let artifacts = reply.value["artifacts"].take();
    let planned = artifacts.as_array().into_iter().flatten().map(|artifact| {
        json!({
            "filename": artifact["filename"],
            "role": artifact["role"],
            "byte_len": artifact["byte_len"],
            "sha256": artifact["sha256"],
        })
    });
    reply.value["artifacts"] = json!([]);
    reply.value["data"]["planned_artifacts"] = Value::Array(planned.collect());
    // A replay carries the original commit's receipt and the tip observed for this call.
    if !reply.value["current_head"].is_null() {
        reply.value["head"] = reply.value["current_head"].clone();
    }
    reply.value["committed"] = json!(false);
    reply.value["dry_run"] = json!(true);
    reply
}
