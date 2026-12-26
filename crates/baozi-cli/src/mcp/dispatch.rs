//! Adapt MCP methods onto the operation registry and session engine.

use std::time::Duration;

use baozi::session::{
    ArtifactRole, BuildAction, QueryKind, Session, SessionControl, SessionReceipt, SessionRequest,
    registry,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json, value::RawValue};

use crate::session_support::{error_report, receipt_failed};

use super::protocol::{Body, INTERNAL_ERROR, INVALID_PARAMS, present};
use super::roots::AuthorizedRoots;

#[derive(Clone, Copy)]
pub(super) enum Method {
    List,
    Call,
}

pub(super) fn initialize(params: Option<&RawValue>) -> Option<(&'static str, Body)> {
    #[derive(Deserialize)]
    struct Initialize<'a> {
        #[serde(rename = "protocolVersion")]
        protocol_version: String,
        #[serde(borrow)]
        capabilities: &'a RawValue,
        #[serde(rename = "clientInfo", borrow)]
        client_info: &'a RawValue,
    }
    #[derive(Deserialize)]
    struct ClientInfo {
        #[serde(rename = "name")]
        _name: String,
        #[serde(rename = "version")]
        _version: String,
    }
    let params = params?.get();
    if !params.starts_with('{') {
        return None;
    }
    let request: Initialize<'_> = serde_json::from_str(params).ok()?;
    if !request.capabilities.get().starts_with('{') || !request.client_info.get().starts_with('{') {
        return None;
    }
    serde_json::from_str::<ClientInfo>(request.client_info.get()).ok()?;
    let version = match request.protocol_version.as_str() {
        "2024-11-05" => "2024-11-05",
        _ => "2025-03-26",
    };
    Some((
        version,
        Body::result(json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "baozi", "version": env!("CARGO_PKG_VERSION")},
        })),
    ))
}

pub(super) fn execute(
    method: Method,
    params: Option<&RawValue>,
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
) -> Body {
    match method {
        Method::List => {
            if control.cancellation.is_cancelled() {
                return Body::error(INTERNAL_ERROR, "request cancelled");
            }
            if params.is_some_and(|raw| !raw.get().starts_with('{')) {
                return Body::error(INVALID_PARAMS, "tools/list params must be an object");
            }
            Body::result(tool_list())
        }
        Method::Call => call(params, session, control, roots),
    }
}

#[derive(Deserialize)]
struct Call<'a> {
    name: String,
    #[serde(default, borrow, deserialize_with = "present")]
    arguments: Option<&'a RawValue>,
}

// Extract only the key for admission. The normal parser still validates the complete
// arguments, preserving the original JSON lexemes for the intent digest.
pub(super) fn mutation_id(params: Option<&RawValue>) -> Option<String> {
    #[derive(Deserialize)]
    struct Key {
        request_id: String,
    }
    let call: Call<'_> = serde_json::from_str(params?.get()).ok()?;
    if !matches!(call.name.as_str(), "edit" | "history") {
        return None;
    }
    let key: Key = serde_json::from_str(call.arguments?.get()).ok()?;
    Some(key.request_id)
}

pub(super) fn compact_receipt(
    request_id: &str,
    head: &baozi::session::SessionHead,
    failed: bool,
) -> Body {
    tool_result(
        &json!({"committed":true,"request_id":request_id,"head":head,"truncated":true}),
        failed,
        InlineImages::default(),
    )
}

fn call(
    params: Option<&RawValue>,
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
) -> Body {
    let Some(params) = params
        .map(RawValue::get)
        .filter(|params| params.starts_with('{'))
    else {
        return Body::error(INVALID_PARAMS, "tools/call requires a params object");
    };
    let call: Call<'_> = match serde_json::from_str(params) {
        Ok(call) => call,
        Err(error) => return Body::error(INVALID_PARAMS, error.to_string()),
    };
    let arguments = call.arguments.unwrap_or_else(|| {
        serde_json::from_str::<&RawValue>("{}").expect("valid empty JSON object")
    });
    if !arguments.get().starts_with('{') {
        return Body::error(INVALID_PARAMS, "tool arguments must be an object");
    }
    if arguments.get().len() > session.budget().max_request_bytes {
        return Body::error(
            INVALID_PARAMS,
            "tool arguments exceed the session request byte budget",
        );
    }
    let request = match registry::parse_tool(&call.name, arguments) {
        Ok(request) => request,
        Err(error) => {
            return Body::error(
                INVALID_PARAMS,
                format!("{}. {}", error.message, usage(&call.name, arguments)),
            );
        }
    };
    let inline_outputs = match &request {
        SessionRequest::Edit(_) | SessionRequest::Query(QueryKind::Render(_)) => true,
        SessionRequest::Build(build) => build.action == BuildAction::Build,
        _ => false,
    };
    match control
        .check()
        .and_then(|()| roots.check(&request))
        .and_then(|()| super::disk::execute(request, session, control, roots))
    {
        Ok(receipt) => {
            let failed = receipt_failed(&receipt);
            let images = if inline_outputs && !failed {
                InlineImages::for_receipt(&receipt, session, control)
            } else {
                InlineImages::default()
            };
            let mut body = tool_result(&receipt, failed, images);
            if receipt.committed
                && let Body::Result { committed_head, .. } = &mut body
            {
                *committed_head = Some(Box::new(receipt.head));
            }
            body
        }
        Err(error) => {
            let mut report_control = SessionControl::default();
            report_control.lock_timeout = Duration::from_millis(50);
            report_control.read_only = control.read_only;
            let head = session.head(&report_control).ok();
            tool_result(
                &error_report(&error, head.as_ref()),
                true,
                InlineImages::default(),
            )
        }
    }
}

fn usage(tool: &str, arguments: &RawValue) -> String {
    let Some(operation) = registry::tools().into_iter().find(|op| op.name == tool) else {
        return "Usage: name edit, history, query, or build".into();
    };
    let args: Value = serde_json::from_str(arguments.get()).unwrap_or_default();
    let action = args["action"].as_str();
    let branch = operation.schema["oneOf"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|branch| {
            action.is_some() && branch["properties"]["action"]["const"].as_str() == action
        });
    if let Some(branch) = branch {
        let action = action.expect("matched action");
        let required = branch["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|&key| key != "action")
            .collect::<Vec<_>>();
        let mut hint = format!("Usage: {tool} with action={action}");
        if !required.is_empty() {
            hint.push_str(&format!(" and required keys {}", required.join(", ")));
        }
        return hint;
    }
    if tool == "edit" {
        return "Usage: edit with request_id, expected_head (e.g. force_latest), and a nonempty ops array".into();
    }
    let actions = &operation
        .fields
        .iter()
        .find(|field| field.path == "action")
        .expect("tool actions")
        .values;
    format!("Usage: {tool} with action={}", actions.join("|"))
}

#[derive(Default)]
struct InlineImages {
    content: Vec<Value>,
    bytes: usize,
    omitted: usize,
}

impl InlineImages {
    const COUNT_LIMIT: usize = 4;
    const BYTE_LIMIT: usize = 4 * 1024 * 1024;

    fn for_receipt(receipt: &SessionReceipt, session: &Session, control: &SessionControl) -> Self {
        let mut images = Self::default();
        if let Some(png) = &receipt.preview_png {
            images.push(png);
            return images;
        }
        for artifact in receipt.artifacts.iter().filter(|artifact| {
            matches!(
                artifact.role,
                ArtifactRole::Preview | ArtifactRole::VisualDiff
            )
        }) {
            let remaining = Self::BYTE_LIMIT - images.bytes;
            if artifact.byte_len > remaining as u64 || images.content.len() == Self::COUNT_LIMIT {
                images.omitted += 1;
                continue;
            }
            match session.read_artifact_bytes(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                remaining,
                control,
            ) {
                Ok(raw) => images.push(&raw.bytes),
                Err(_) => images.omitted += 1,
            }
        }
        images
    }

    fn push(&mut self, png: &[u8]) {
        if self.content.len() == Self::COUNT_LIMIT
            || png.len() > Self::BYTE_LIMIT - self.bytes
            || !png.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            self.omitted += 1;
            return;
        }
        self.bytes += png.len();
        self.content
            .push(json!({"type": "image", "mimeType": "image/png", "data": STANDARD.encode(png)}));
    }
}

fn tool_result(value: &impl Serialize, is_error: bool, images: InlineImages) -> Body {
    let text = if images.omitted == 0 {
        serde_json::to_string(value)
    } else {
        serde_json::to_value(value).and_then(|mut metadata| {
            metadata["inline_images"] = json!({"truncated": true, "attached": images.content.len(), "omitted": images.omitted});
            serde_json::to_string(&metadata)
        })
    };
    let Ok(text) = text else {
        return Body::error(INTERNAL_ERROR, "serialize tool receipt");
    };
    let mut content = vec![json!({"type": "text", "text": text})];
    content.extend(images.content);
    Body::result(json!({"content": content, "isError": is_error}))
}

fn tool_list() -> Value {
    let tools = registry::tools().into_iter().map(|op| {
        let mut properties = Map::new();
        for field in &op.fields {
            let schema = if field.path == "action" && !field.values.is_empty() {
                json!({"type": "string", "enum": field.values})
            } else {
                find_property(&op.schema, field.path).map_or_else(|| json!({}), compact_property)
            };
            properties.insert(field.path.into(), schema);
        }
        let required: Vec<_> = op.fields.iter().filter(|field| field.required).map(|field| field.path).collect();
        let all_of = action_requirements(&op.schema, &required);
        let mut schema = json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
        if !all_of.is_empty() {
            schema["allOf"] = json!(all_of);
        }
        json!({
            "name": op.name,
            "description": format!("{} See query describe for full schema.", op.description),
            "inputSchema": schema,
        })
    }).collect::<Vec<_>>();
    json!({"tools": tools})
}

fn action_requirements(schema: &Value, common: &[&str]) -> Vec<Value> {
    schema["oneOf"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|branch| {
            let action = branch["properties"]["action"]["const"].as_str()?;
            let required: Vec<_> = branch["required"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .filter(|field| *field != "action" && !common.contains(field))
                .collect();
            if required.is_empty() && branch.get("not").is_none() {
                return None;
            }
            let mut condition = json!({"properties": {"action": {"const": action}}});
            if !common.contains(&"action") {
                condition["required"] = json!(["action"]);
            }
            let mut consequent = json!({});
            if !required.is_empty() {
                consequent["required"] = json!(required);
            }
            if let Some(exclusion) = branch.get("not") {
                consequent["not"] = exclusion.clone();
            }
            // A required field may also narrow a merged optional property (e.g. a
            // materialization action requires an object, not null).
            for field in required {
                let branch_schema = compact_property(&branch["properties"][field]);
                if find_property(schema, field)
                    .is_some_and(|merged| compact_property(merged) != branch_schema)
                {
                    consequent["properties"][field] = branch_schema;
                }
            }
            Some(json!({"if": condition, "then": consequent}))
        })
        .collect()
}

fn find_property<'a>(schema: &'a Value, field: &str) -> Option<&'a Value> {
    schema["properties"].get(field).or_else(|| {
        schema["oneOf"]
            .as_array()?
            .iter()
            .find_map(|branch| branch["properties"].get(field))
    })
}

fn compact_property(schema: &Value) -> Value {
    let mut compact = Map::new();
    for key in [
        "type",
        "enum",
        "const",
        "minLength",
        "maxLength",
        "minItems",
        "minimum",
        "maximum",
        "pattern",
    ] {
        if let Some(value) = schema.get(key) {
            compact.insert(key.into(), value.clone());
        }
    }
    if let Some(items) = schema.get("items") {
        let item = if items.get("oneOf").is_some() {
            json!({"type": "object"})
        } else {
            compact_property(items)
        };
        compact.insert("items".into(), item);
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(variants) = schema[key].as_array() {
            let mut options = Vec::new();
            for option in variants.iter().map(compact_property) {
                if !options.contains(&option) {
                    options.push(option);
                }
            }
            // Dropping nested keys can make alternatives identical or overlap.
            if let [Value::Object(option)] = options.as_slice()
                && option.keys().all(|key| !compact.contains_key(key))
            {
                compact.extend(option.clone());
            } else {
                compact.insert("anyOf".into(), json!(options));
            }
        }
    }
    Value::Object(compact)
}

#[cfg(test)]
mod tests;
