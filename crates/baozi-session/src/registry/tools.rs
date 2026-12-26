use serde_json::{Map, Value, json};

use super::{Dimension, Field, Operation};

mod payloads;

pub(crate) fn entries() -> Vec<Operation> {
    vec![edit(), history(), query(), build()]
}

fn edit() -> Operation {
    let (defs, ops) = edit_definitions();
    let mut schema = object(
        json!({
            "request_id": request_id(),
            "expected_head": expected_head(),
            "ops": { "type": "array", "minItems": 1, "items": { "oneOf": ops } },
            "asset_ingest": nullable(payloads::asset_ingest()),
            "import_policy": nullable(payloads::import_policy()),
            "verify": payloads::verify(),
            "outputs": object(payloads::output_properties(), &[]),
            "materialize": nullable(payloads::materialize()),
            "message": nullable(text()),
        }),
        &["request_id", "expected_head", "ops"],
    );
    schema["$defs"] = Value::Object(defs);
    Operation {
        name: "edit",
        description: "Commit verified edits. Batch write_module ops for atomic write-through in bound --recipe workspaces.",
        schema,
        fields: vec![
            field("request_id", Dimension::Text, true, false, &[]),
            field(
                "expected_head",
                Dimension::Other,
                true,
                false,
                &["force_latest"],
            ),
            field("ops", Dimension::Other, true, false, &[]),
            field("asset_ingest", Dimension::Other, false, true, &[]),
            field("import_policy", Dimension::Other, false, true, &[]),
            field("verify", Dimension::Other, false, false, &[]),
            field("outputs", Dimension::Other, false, false, &[]),
            field("materialize", Dimension::Other, false, true, &[]),
            field("message", Dimension::Text, false, true, &[]),
        ],
        example: json!({ "request_id": "add-part", "expected_head": "force_latest", "ops": [
            { "op": "write_module", "path": "main.bzi", "content": "bzi 1\nuse \"./part.bzi\" as parts\nbody = parts.block()\nnode { source: body }\n" },
            { "op": "write_module", "path": "part.bzi", "content": "bzi 1\npart block() -> shape { box(10mm, 10mm, 20mm) }\n" }
        ] }),
    }
}

fn edit_definitions() -> (Map<String, Value>, Vec<Value>) {
    let mut defs = Map::new();
    let mut ops = Vec::new();
    for operation in super::edit_ops() {
        let mut schema = operation.schema;
        if let Some(Value::Object(subdefs)) = schema
            .as_object_mut()
            .expect("edit object schema")
            .remove("$defs")
        {
            defs.extend(subdefs);
        }
        ops.push(schema);
    }
    (defs, ops)
}

const HISTORY_ACTIONS: &[&str] = &[
    "status",
    "log",
    "checkpoint_create",
    "checkpoint_list",
    "checkpoint_delete",
    "undo",
    "redo",
    "rollback",
];

fn history() -> Operation {
    Operation {
        name: "history",
        description: "Read history, manage checkpoints, undo, redo, or roll back.",
        schema: json!({ "type": "object", "oneOf": [
            action("status", json!({}), &[]),
            action("log", json!({"before": nullable(count()), "limit": {"type": "integer", "minimum": 1, "maximum": 1024}}), &[]),
            action("checkpoint_list", json!({}), &[]),
            mutation("checkpoint_create", json!({"name": text(), "note": nullable(text()), "overwrite": flag()}), &["name"]),
            mutation("checkpoint_delete", json!({"name": text()}), &["name"]),
            mutation("undo", json!({"message": nullable(text())}), &[]),
            mutation("redo", json!({"message": nullable(text())}), &[]),
            mutation("rollback", json!({"target": revision(), "message": nullable(text())}), &["target"]),
        ] }),
        fields: vec![
            field("action", Dimension::Text, true, false, HISTORY_ACTIONS),
            field("request_id", Dimension::Text, false, false, &[]),
            field(
                "expected_head",
                Dimension::Other,
                false,
                false,
                &["force_latest"],
            ),
            field("before", Dimension::Count, false, true, &[]),
            field("limit", Dimension::Count, false, false, &[]),
            field("name", Dimension::Text, false, false, &[]),
            field("note", Dimension::Text, false, true, &[]),
            field("overwrite", Dimension::Boolean, false, false, &[]),
            field("message", Dimension::Text, false, true, &[]),
            field(
                "target",
                Dimension::Other,
                false,
                false,
                &["head", "genesis"],
            ),
        ],
        example: json!({"action": "status"}),
    }
}

const QUERY_ACTIONS: &[&str] = &[
    "describe",
    "summary",
    "status",
    "inspect",
    "lint",
    "validate",
    "diff",
    "read_artifact",
    "render",
];

fn query() -> Operation {
    let mut describe = action(
        "describe",
        json!({"op": nullable(text()), "topic": nullable(text())}),
        &[],
    );
    describe["not"] = json!({"type":"object", "required":["op","topic"]});
    Operation {
        name: "query",
        description: "Inspect, lint, render, or compare revisions and read schemas or artifact bytes.",
        schema: json!({ "type": "object", "oneOf": [
            describe,
            action("summary", json!({"revision": revision()}), &[]),
            action("status", json!({"revision": revision()}), &[]),
            action("inspect", json!({"revision": revision(), "def": nullable(text())}), &[]),
            action("lint", json!({"revision": revision(), "verify": payloads::verify(), "delivery": payloads::delivery()}), &[]),
            action("validate", json!({"revision": revision(), "verify": payloads::verify(), "delivery": payloads::delivery()}), &[]),
            action("diff", json!({"revision": revision(), "against": revision()}), &["against"]),
            action("read_artifact", json!({
                "store_instance_id": id(), "artifact_id": id(), "offset": count(),
                "max_bytes": {"type": "integer", "minimum": 1, "maximum": crate::artifact::MAX_CHUNK_BYTES},
            }), &["store_instance_id", "artifact_id"]),
            action("render", payloads::render_query(), &[]),
        ] }),
        fields: vec![
            field("action", Dimension::Text, true, false, QUERY_ACTIONS),
            field("op", Dimension::Text, false, true, &[]),
            field("topic", Dimension::Text, false, true, &[]),
            field(
                "revision",
                Dimension::Other,
                false,
                false,
                &["head", "genesis"],
            ),
            field("def", Dimension::Text, false, true, &[]),
            field(
                "against",
                Dimension::Other,
                false,
                false,
                &["head", "genesis"],
            ),
            field("verify", Dimension::Other, false, false, &[]),
            field("delivery", Dimension::Other, false, false, &[]),
            field("store_instance_id", Dimension::Text, false, false, &[]),
            field("artifact_id", Dimension::Text, false, false, &[]),
            field("offset", Dimension::Count, false, false, &[]),
            field("max_bytes", Dimension::Count, false, false, &[]),
            field("mode", Dimension::Text, false, false, &[]),
            field(
                "shading",
                Dimension::Text,
                false,
                true,
                crate::RenderShading::NAMES,
            ),
            field("pose_at", Dimension::Other, false, true, &[]),
            field("clip", Dimension::Text, false, true, &[]),
            field("layout", Dimension::Text, false, true, &[]),
            field("view", Dimension::Other, false, true, &[]),
            field("size", Dimension::Count, false, true, &[]),
            field("vlm_hud", Dimension::Boolean, false, false, &[]),
            field("section_plane", Dimension::Text, false, true, &[]),
            field("focus_part", Dimension::Text, false, true, &[]),
            field("ghost_alpha", Dimension::Unitless, false, true, &[]),
            field("ssao", Dimension::Boolean, false, false, &[]),
            field("no_grid", Dimension::Boolean, false, false, &[]),
            field("no_overlay", Dimension::Boolean, false, false, &[]),
        ],
        example: json!({"action": "summary"}),
    }
}

fn build() -> Operation {
    let mut properties = payloads::output_properties();
    properties
        .as_object_mut()
        .expect("build output fields")
        .extend(Map::from_iter([
            ("action".into(), json!({"const": "build"})),
            ("revision".into(), revision()),
            ("lint".into(), nullable(payloads::verify())),
            ("pose".into(), payloads::pose()),
            ("materialize".into(), nullable(payloads::materialize())),
        ]));
    let mut generate = object(properties.clone(), &[]);
    let non_null = |field: &str| properties[field]["anyOf"][0].clone();
    generate["if"] = json!({
        "type": "object", "required": ["materialize"],
        "properties": {"materialize": payloads::materialize()},
    });
    generate["then"] = json!({"anyOf": [
        {"type": "object", "required": ["renders"], "properties": {"renders": {"type": "array", "minItems": 1}}},
        {"type": "object", "required": ["exports"], "properties": {"exports": {"type": "array", "minItems": 1}}},
        {"type": "object", "required": ["visual_diff"], "properties": {"visual_diff": non_null("visual_diff")}},
        {"type": "object", "required": ["checkout_recipe"], "properties": {"checkout_recipe": non_null("checkout_recipe")}},
    ]});
    Operation {
        name: "build",
        description: "Build and pin artifacts from a revision or deliver retained artifacts to authorized paths.",
        schema: json!({"type": "object", "oneOf": [generate, action("materialize", json!({
            "revision": revision(),
            "materialize": payloads::materialize(),
            "artifact_ids": array(id()),
        }), &["materialize"])]}),
        fields: vec![
            field(
                "action",
                Dimension::Text,
                false,
                false,
                &["build", "materialize"],
            ),
            field(
                "revision",
                Dimension::Other,
                false,
                false,
                &["head", "genesis"],
            ),
            field("lint", Dimension::Other, false, true, &[]),
            field("pose", Dimension::Other, false, false, &[]),
            field("delivery", Dimension::Other, false, false, &[]),
            field("renders", Dimension::Other, false, false, &[]),
            field("exports", Dimension::Other, false, false, &[]),
            field("visual_diff", Dimension::Other, false, true, &[]),
            field("checkout_recipe", Dimension::Other, false, true, &[]),
            field("materialize", Dimension::Other, false, true, &[]),
            field("artifact_ids", Dimension::Other, false, false, &[]),
        ],
        example: json!({"action": "build", "checkout_recipe": {"filename": "model.bzi"}}),
    }
}

fn action(action: &str, mut properties: Value, required: &[&str]) -> Value {
    properties["action"] = json!({"const": action});
    let mut required = required.to_vec();
    required.push("action");
    object(properties, &required)
}

fn mutation(name: &str, mut properties: Value, required: &[&str]) -> Value {
    properties["request_id"] = request_id();
    properties["expected_head"] = expected_head();
    let mut required = required.to_vec();
    required.extend(["request_id", "expected_head"]);
    action(name, properties, &required)
}

fn expected_head() -> Value {
    json!({"oneOf": [{"const": "force_latest"}, object(json!({"exact": object(json!({
        "store_instance_id": id(), "commit_seq": count(), "recipe_rev": nullable(id()),
    }), &["store_instance_id", "commit_seq", "recipe_rev"])}), &["exact"])]})
}

fn revision() -> Value {
    json!({"oneOf": [string_enum(&["head", "genesis"]), object(json!({"commit": id()}), &["commit"]), object(json!({"checkpoint": text()}), &["checkpoint"])]})
}

fn field(
    path: &'static str,
    dimension: Dimension,
    required: bool,
    nullable: bool,
    values: &'static [&'static str],
) -> Field {
    Field {
        path,
        dimension,
        required,
        nullable,
        values,
    }
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "additionalProperties": false, "properties": properties, "required": required})
}

fn id() -> Value {
    json!({"type": "string", "pattern": "^[0-9a-f]{64}$"})
}

fn request_id() -> Value {
    json!({"type": "string", "minLength": 1, "maxLength": 256})
}

fn text() -> Value {
    json!({ "type": "string" })
}
fn flag() -> Value {
    json!({ "type": "boolean" })
}
fn count() -> Value {
    json!({ "type": "integer", "minimum": 0 })
}
fn number() -> Value {
    json!({ "type": "number" })
}
fn array(items: Value) -> Value {
    json!({ "type": "array", "items": items })
}
fn nullable(value: Value) -> Value {
    json!({ "anyOf": [value, { "type": "null" }] })
}
fn string_enum(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}
