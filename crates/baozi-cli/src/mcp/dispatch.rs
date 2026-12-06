//! Adapt MCP methods onto the operation registry and session engine.

use std::time::Duration;

use baozi::session::{Session, SessionControl, registry};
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

fn call(
    params: Option<&RawValue>,
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
) -> Body {
    #[derive(Deserialize)]
    struct Call<'a> {
        name: String,
        #[serde(default, borrow, deserialize_with = "present")]
        arguments: Option<&'a RawValue>,
    }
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
        Err(error) => return Body::error(INVALID_PARAMS, error.message),
    };
    match control
        .check()
        .and_then(|()| roots.check(&request))
        .and_then(|()| session.execute(request, control))
    {
        Ok(receipt) => tool_result(&receipt, receipt_failed(&receipt)),
        Err(error) => {
            let report_control = SessionControl {
                lock_timeout: Duration::from_millis(50),
                read_only: control.read_only,
                ..SessionControl::default()
            };
            let head = session.head(&report_control).ok();
            tool_result(&error_report(&error, head.as_ref()), true)
        }
    }
}

fn tool_result(value: &impl Serialize, is_error: bool) -> Body {
    match serde_json::to_string(value) {
        Ok(text) => {
            Body::result(json!({"content": [{"type": "text", "text": text}], "isError": is_error}))
        }
        Err(error) => Body::error(INTERNAL_ERROR, error.to_string()),
    }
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
            if required.is_empty() {
                return None;
            }
            let mut condition = json!({"properties": {"action": {"const": action}}});
            if !common.contains(&"action") {
                condition["required"] = json!(["action"]);
            }
            let mut consequent = json!({"required": required});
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
            let options: Vec<_> = variants.iter().map(compact_property).collect();
            // Dropping nested keys can make alternatives overlap.
            compact.insert("anyOf".into(), json!(options));
        }
    }
    Value::Object(compact)
}

#[cfg(test)]
mod tests;
