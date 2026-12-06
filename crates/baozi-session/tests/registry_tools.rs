use baozi_session::{SessionRequest, registry};
use serde_json::{Value, json, value::to_raw_value};

fn assert_round_trip(tool: &str, input: Value) {
    let operation = registry::tools()
        .into_iter()
        .find(|entry| entry.name == tool)
        .unwrap();
    assert!(
        accepts(&operation.schema, &operation.schema, &input),
        "{tool}: {input}"
    );
    let parsed = registry::parse_tool(tool, &to_raw_value(&input).unwrap()).unwrap();
    let tagged = serde_json::to_string(&parsed).unwrap();
    let mut encoded =
        serde_json::to_value(serde_json::from_str::<SessionRequest>(&tagged).unwrap()).unwrap();
    assert_eq!(
        encoded.as_object_mut().unwrap().remove("tool"),
        Some(json!(tool))
    );
    assert!(
        accepts(&operation.schema, &operation.schema, &encoded),
        "{tool}: {encoded}"
    );
    let reparsed = registry::parse_tool(tool, &to_raw_value(&encoded).unwrap()).unwrap();
    assert_eq!(serde_json::to_string(&reparsed).unwrap(), tagged);
}

#[test]
fn every_tool_example_and_action_round_trips_in_both_request_envelopes() {
    let examples = registry::tools();
    assert_eq!(
        examples
            .iter()
            .map(|example| example.name)
            .collect::<Vec<_>>(),
        ["edit", "history", "query", "build"]
    );
    for entry in examples {
        assert_round_trip(entry.name, entry.example);
    }

    let id = "a".repeat(64);
    let exact = json!({"exact": {"store_instance_id": id, "commit_seq": 7, "recipe_rev": null}});
    for input in [
        json!({"action": "log", "before": 22, "limit": 5}),
        json!({"action": "checkpoint_create", "name": "working", "request_id": "1", "expected_head": exact, "overwrite": true}),
        json!({"action": "checkpoint_list"}),
        json!({"action": "checkpoint_delete", "name": "working", "request_id": "2", "expected_head": "force_latest"}),
        json!({"action": "undo", "request_id": "3", "expected_head": exact, "message": "undo placement"}),
        json!({"action": "rollback", "target": {"commit": id}, "request_id": "4", "expected_head": exact, "message": "restore checkpoint"}),
    ] {
        assert_round_trip("history", input);
    }
    for input in [
        json!({"action": "describe", "op": "box"}),
        json!({"action": "inspect", "revision": {"checkpoint": "working"}, "def": "body"}),
        json!({"action": "lint", "verify": {"strict": true, "for_export": "glb", "fail_on": "warning",
            "contact_config": {"enabled": true, "contact_tolerance_meters": 0.001, "max_reported_pairs": 8},
            "pose": {"kind": "at_time", "clip": {"index": 0}, "time_seconds": 1.25}},
            "delivery": {"target": "unity", "normal_handedness": "opengl"}}),
        json!({"action": "diff", "against": "genesis"}),
        json!({"action": "read_artifact", "store_instance_id": id, "artifact_id": id, "offset": 17, "max_bytes": 4096}),
    ] {
        assert_round_trip("query", input);
    }
    assert_round_trip(
        "build",
        json!({
            "action": "build", "delivery": {"target": "web", "pack_uvs": true, "uv_destination": {"new": 1}},
            "renders": [{"filename": "normal.png", "mode": "normals", "view": "iso", "size": 32}],
            "exports": [{"filename": "model.glb", "compress": "meshopt", "bake_at": {"kind": "at_time", "time_seconds": 0.25}}],
            "visual_diff": {"against": {"checkpoint": "before"}, "render": {"filename": "diff.png"}},
            "checkout_recipe": {"filename": "recipe.bzi", "format": "bzi", "template": true, "asset_lock_filename": "lock.json"}
        }),
    );
    assert_round_trip(
        "build",
        json!({"action": "materialize", "artifact_ids": [id], "materialize": {"output_dir": "out", "overwrite": true, "target_filenames": {"old.glb": "new.glb"}}}),
    );
    assert_round_trip(
        "edit",
        json!({
            "request_id": "with-assets", "expected_head": exact,
            "ops": [{"op": "replace_recipe", "recipe": {"schema_version": 1}}, {"op": "set_name", "name": null}],
            "asset_ingest": {"files": {"source.bin": [0, 255]}, "expected_asset_lock": {"assets": {}}},
            "import_policy": {"strict": true, "image_load_policy": "load"}, "materialize": {"output_dir": "out"}
        }),
    );
    let tagged_uint = json!({"request_id":"typed", "expected_head":"force_latest",
        "ops":[{"op":"set_param","name":"count","value":{"kind":"uint","value":2}}]});
    assert!(accepts(
        &registry::tools()[0].schema,
        &registry::tools()[0].schema,
        &tagged_uint
    ));
    assert!(registry::parse_tool("edit", &to_raw_value(&tagged_uint).unwrap()).is_ok());
}

#[test]
fn describe_and_parse_tool_agree_on_checkout_format_and_export_compression() {
    use baozi_session::{CheckoutRecipeFormat, DeliveryCompression};

    let described = registry::describe(Some("build")).unwrap();
    let outputs = &described["tools"][0]["schema"]["oneOf"][0]["properties"];
    assert_eq!(
        outputs["exports"]["items"]["properties"]["compress"]["anyOf"][0]["enum"],
        json!(["none", "quantize", "meshopt"])
    );
    assert_eq!(
        outputs["checkout_recipe"]["anyOf"][0]["properties"]["format"]["enum"],
        json!(["json", "bzi"])
    );

    let payload = to_raw_value(&json!({
        "exports": [{"filename":"model.usdz", "compress":"none"}, {"filename":"model.glb", "compress":null}],
        "checkout_recipe": {"filename":"model.bzi", "format":"bzi"},
    })).unwrap();
    let SessionRequest::Build(request) = registry::parse_tool("build", &payload).unwrap() else {
        panic!("expected a build request");
    };
    assert_eq!(request.exports[0].compress, Some(DeliveryCompression::None));
    assert_eq!(request.exports[1].compress, None);
    assert_eq!(
        request.checkout_recipe.unwrap().format,
        CheckoutRecipeFormat::Bzi
    );
}

#[test]
fn invalid_tool_arguments_are_rejected_by_both_schema_and_decoder() {
    for (tool, input) in [
        (
            "edit",
            json!({"request_id": "a", "ops": [{"op": "set_name", "name": null}]}),
        ),
        (
            "edit",
            json!({"request_id": "a", "expected_head": "force_latest", "ops": [{"op": "set_name"}]}),
        ),
        (
            "edit",
            json!({"request_id": "a", "expected_head": "force_latest", "ops": [{"op": "not_an_op"}]}),
        ),
        (
            "edit",
            json!({"request_id":"a", "expected_head":"force_latest", "ops":[{"op":"set_param","name":"count","value":{"kind":"uint","value":"2"}}]}),
        ),
        (
            "edit",
            json!({"request_id": "a", "expected_head": "force_latest", "ops": [{"op": "set_name", "name": null}], "asset_ingest": {"files": {"a": [256]}}}),
        ),
        ("history", json!({"action": "undo", "request_id": "a"})),
        ("history", json!({"action": "status", "request_id": "a"})),
        (
            "history",
            json!({"action": "undo", "request_id": "a", "expected_head": {"exact": {"store_instance_id": "a".repeat(64), "commit_seq": 7}}}),
        ),
        ("query", json!({"action": "diff"})),
        (
            "query",
            json!({"action": "read_artifact", "artifact_id": "a".repeat(64)}),
        ),
        (
            "query",
            json!({"action": "lint", "verify": {"pose": {"kind": "rest", "time_seconds": 0}}}),
        ),
        ("build", json!({"action": "inspect"})),
        (
            "build",
            json!({"delivery": {"target": "unreal", "normal_handedness": "direct-x"}}),
        ),
        ("build", json!({"checkout_recipe": {"template": true}})),
        (
            "build",
            json!({"checkout_recipe": {"filename":"model.bzi", "format":"binary"}}),
        ),
        (
            "build",
            json!({"exports": [{"filename":"model.glb", "compress":"draco"}]}),
        ),
        ("build", json!({"action": "materialize"})),
        (
            "build",
            json!({"action":"materialize", "materialize":{"output_dir":"out"}, "exports":[{"filename":"out.glb"}]}),
        ),
        (
            "build",
            json!({"action":"build", "artifact_ids":["a".repeat(64)]}),
        ),
        ("build", json!({"materialize":{"output_dir":"out"}})),
        (
            "build",
            json!({"visual_diff":{"against":"head", "render":{"filename":"diff.png", "mode":"shaded"}}}),
        ),
    ] {
        let operation = registry::tools()
            .into_iter()
            .find(|entry| entry.name == tool)
            .unwrap();
        assert!(
            !accepts(&operation.schema, &operation.schema, &input),
            "{tool}: {input}"
        );
        assert!(
            registry::parse_tool(tool, &to_raw_value(&input).unwrap()).is_err(),
            "{tool}: {input}"
        );
        let mut tagged = input;
        tagged["tool"] = json!(tool);
        assert!(
            serde_json::from_str::<SessionRequest>(&tagged.to_string()).is_err(),
            "{tagged}"
        );
    }
    assert!(registry::parse_tool("no_such_tool", &to_raw_value(&json!({})).unwrap()).is_err());
}

// Evaluate the JSON Schema vocabulary used by the tool registry without adding a dependency.
fn accepts(root: &Value, schema: &Value, value: &Value) -> bool {
    if let Some(reference) = schema["$ref"].as_str() {
        return accepts(
            root,
            root.pointer(reference.strip_prefix('#').unwrap()).unwrap(),
            value,
        );
    }
    if let Some(variants) = schema["oneOf"].as_array()
        && variants
            .iter()
            .filter(|variant| accepts(root, variant, value))
            .count()
            != 1
    {
        return false;
    }
    if let Some(variants) = schema["anyOf"].as_array()
        && !variants.iter().any(|variant| accepts(root, variant, value))
    {
        return false;
    }
    if let Some(condition) = schema.get("if")
        && accepts(root, condition, value)
        && !accepts(root, &schema["then"], value)
    {
        return false;
    }
    if let Some(types) = schema["type"].as_array() {
        return types
            .iter()
            .any(|kind| accepts(root, &json!({"type": kind}), value));
    }
    if schema.get("const").is_some_and(|literal| literal != value)
        || schema["enum"]
            .as_array()
            .is_some_and(|choices| !choices.contains(value))
    {
        return false;
    }
    match schema["type"].as_str() {
        None => true,
        Some("object") => value.as_object().is_some_and(|object| {
            schema["required"].as_array().is_none_or(|keys| {
                keys.iter()
                    .all(|key| object.contains_key(key.as_str().unwrap()))
            }) && object
                .iter()
                .all(|(key, value)| match schema["properties"].get(key) {
                    Some(field) => accepts(root, field, value),
                    None => match &schema["additionalProperties"] {
                        Value::Bool(false) => false,
                        additional @ Value::Object(_) => accepts(root, additional, value),
                        _ => true,
                    },
                })
        }),
        Some("array") => value.as_array().is_some_and(|items| {
            within(schema, "minItems", "maxItems", items.len() as f64)
                && items
                    .iter()
                    .all(|item| accepts(root, &schema["items"], item))
        }),
        Some("string") => value.as_str().is_some_and(|value| {
            within(
                schema,
                "minLength",
                "maxLength",
                value.chars().count() as f64,
            ) && schema["pattern"].as_str().is_none_or(|pattern| {
                assert_eq!(pattern, "^[0-9a-f]{64}$");
                value.len() == 64
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
        }),
        Some("integer") => {
            (value.is_i64() || value.is_u64())
                && value
                    .as_f64()
                    .is_some_and(|number| within(schema, "minimum", "maximum", number))
        }
        Some("number") => value
            .as_f64()
            .is_some_and(|number| within(schema, "minimum", "maximum", number)),
        Some("boolean") => value.is_boolean(),
        Some("null") => value.is_null(),
        Some(other) => panic!("unexpected schema type {other}"),
    }
}

fn within(schema: &Value, min: &str, max: &str, value: f64) -> bool {
    schema[min].as_f64().is_none_or(|minimum| value >= minimum)
        && schema[max].as_f64().is_none_or(|maximum| value <= maximum)
}
