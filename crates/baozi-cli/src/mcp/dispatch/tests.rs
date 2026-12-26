use super::*;

// Evaluate the JSON Schema keywords used by the compact tool catalog for the
// representative payloads below. In particular, `if` succeeds only when its
// property constraints and required fields match, activating its `then` schema.
fn matches_schema(schema: &Value, value: &Value) -> bool {
    if schema
        .get("not")
        .is_some_and(|excluded| matches_schema(excluded, value))
    {
        return false;
    }
    if let Some(kind) = schema["type"].as_str() {
        let correct = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            _ => panic!("unexpected schema type {kind}"),
        };
        if !correct {
            return false;
        }
    }
    if schema
        .get("const")
        .is_some_and(|expected| expected != value)
        || schema["enum"]
            .as_array()
            .is_some_and(|options| !options.contains(value))
        || schema["anyOf"]
            .as_array()
            .is_some_and(|options| !options.iter().any(|option| matches_schema(option, value)))
        || schema["allOf"].as_array().is_some_and(|conditions| {
            !conditions
                .iter()
                .all(|condition| matches_schema(condition, value))
        })
        || schema.get("if").is_some_and(|condition| {
            matches_schema(condition, value) && !matches_schema(&schema["then"], value)
        })
    {
        return false;
    }
    if let Some(object) = value.as_object() {
        if schema["required"].as_array().is_some_and(|required| {
            required
                .iter()
                .any(|field| !object.contains_key(field.as_str().unwrap()))
        }) {
            return false;
        }
        for (field, member) in object {
            match schema["properties"].get(field) {
                Some(property) if !matches_schema(property, member) => return false,
                None if schema["additionalProperties"] == false => return false,
                _ => (),
            }
        }
    }
    if let Some(array) = value.as_array() {
        if schema["minItems"]
            .as_u64()
            .is_some_and(|minimum| (array.len() as u64) < minimum)
        {
            return false;
        }
        if let Some(items) = schema.get("items")
            && array.iter().any(|item| !matches_schema(items, item))
        {
            return false;
        }
    }
    if let Some(text) = value.as_str() {
        let len = text.chars().count() as u64;
        if schema["minLength"]
            .as_u64()
            .is_some_and(|minimum| len < minimum)
            || schema["maxLength"]
                .as_u64()
                .is_some_and(|maximum| len > maximum)
        {
            return false;
        }
        if let Some(pattern) = schema["pattern"].as_str() {
            assert_eq!(pattern, "^[0-9a-f]{64}$");
            if text.len() != 64
                || !text
                    .bytes()
                    .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
            {
                return false;
            }
        }
    }
    if let Some(number) = value.as_f64()
        && (schema["minimum"]
            .as_f64()
            .is_some_and(|minimum| number < minimum)
            || schema["maximum"]
                .as_f64()
                .is_some_and(|maximum| number > maximum))
    {
        return false;
    }
    true
}

#[test]
fn compact_schema_matches_required_fields_for_every_tool_action() {
    let id = "a".repeat(64);
    let samples: &[(&str, Value, &[&str])] = &[
        (
            "edit",
            json!({"request_id":"edit", "expected_head":"force_latest", "ops":[{"op":"set_name", "name":"test"}]}),
            &["request_id", "expected_head", "ops"],
        ),
        ("history", json!({"action":"status"}), &["action"]),
        ("history", json!({"action":"log", "limit": 10}), &["action"]),
        ("history", json!({"action":"checkpoint_list"}), &["action"]),
        (
            "history",
            json!({"action":"checkpoint_create", "request_id":"create", "expected_head":"force_latest", "name":"saved"}),
            &["action", "request_id", "expected_head", "name"],
        ),
        (
            "history",
            json!({"action":"checkpoint_delete", "request_id":"delete", "expected_head":"force_latest", "name":"saved"}),
            &["action", "request_id", "expected_head", "name"],
        ),
        (
            "history",
            json!({"action":"undo", "request_id":"undo", "expected_head":"force_latest"}),
            &["action", "request_id", "expected_head"],
        ),
        (
            "history",
            json!({"action":"redo", "request_id":"redo", "expected_head":"force_latest"}),
            &["action", "request_id", "expected_head"],
        ),
        (
            "history",
            json!({"action":"rollback", "request_id":"rollback", "expected_head":"force_latest", "target":{"commit":id}}),
            &["action", "request_id", "expected_head", "target"],
        ),
        ("query", json!({"action":"describe"}), &["action"]),
        (
            "query",
            json!({"action":"describe", "topic":"primer"}),
            &["action"],
        ),
        ("query", json!({"action":"summary"}), &["action"]),
        ("query", json!({"action":"status"}), &["action"]),
        ("query", json!({"action":"inspect"}), &["action"]),
        ("query", json!({"action":"lint"}), &["action"]),
        ("query", json!({"action":"validate"}), &["action"]),
        (
            "query",
            json!({"action":"render", "shading":"toon", "layout":"single", "view":"iso", "section_plane":"+z=2mm"}),
            &["action"],
        ),
        (
            "query",
            json!({"action":"render", "mode":"depth", "size":161}),
            &["action"],
        ),
        (
            "query",
            json!({"action":"diff", "against":"genesis"}),
            &["action", "against"],
        ),
        (
            "query",
            json!({"action":"read_artifact", "store_instance_id":id, "artifact_id":id, "max_bytes": 10}),
            &["action", "store_instance_id", "artifact_id"],
        ),
        ("build", json!({"action":"build"}), &[]),
        ("build", json!({}), &[]),
        (
            "build",
            json!({"action":"materialize", "materialize":{"output_dir":"exports"}}),
            &["materialize"],
        ),
    ];
    let catalog = tool_list();
    let tools = catalog["tools"].as_array().unwrap();
    for (tool, valid, required) in samples {
        let schema = &tools.iter().find(|entry| entry["name"] == *tool).unwrap()["inputSchema"];
        let accepted = |arguments: &Value, expected: bool| {
            assert_eq!(
                matches_schema(schema, arguments),
                expected,
                "{tool}: {arguments}"
            );
            let raw = RawValue::from_string(arguments.to_string()).unwrap();
            assert_eq!(
                registry::parse_tool(tool, &raw).is_ok(),
                expected,
                "{tool}: {arguments}"
            );
        };
        accepted(valid, true);
        for field in *required {
            let mut missing = valid.clone();
            missing.as_object_mut().unwrap().remove(*field);
            accepted(&missing, false);
        }
        if valid["action"] == "materialize" {
            let mut null = valid.clone();
            null["materialize"] = Value::Null;
            accepted(&null, false);
        }
    }
    let id = RawValue::from_string(r#""tools""#.into()).unwrap();
    let response = super::super::protocol::Response::new(Some(id), Body::result(catalog));
    let frame_bytes = serde_json::to_vec(&response).unwrap().len() + 1;
    assert!(
        frame_bytes < 5_600,
        "tools/list frame uses {frame_bytes} bytes"
    );
}

#[test]
fn inline_images_share_one_raw_byte_budget() {
    let mut images = InlineImages::default();
    let mut png = vec![0; InlineImages::BYTE_LIMIT / 2 + 1];
    png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    images.push(&png);
    images.push(&png);
    assert_eq!(images.content.len(), 1);
    assert_eq!(images.omitted, 1);
    png.truncate(InlineImages::BYTE_LIMIT - images.bytes);
    images.push(&png);
    assert_eq!(images.content.len(), 2);
    assert_eq!(images.bytes, InlineImages::BYTE_LIMIT);
    images.push(&png[..8]);
    assert_eq!(images.content.len(), 2);
    assert_eq!(images.omitted, 2);
}

#[test]
fn compact_describe_excludes_simultaneous_aliases() {
    let catalog = tool_list();
    let tool = catalog["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "query")
        .unwrap();
    assert!(!matches_schema(
        &tool["inputSchema"],
        &json!({"action":"describe","op":"box","topic":"box"})
    ));
}
