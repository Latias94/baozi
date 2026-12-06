use baozi_model::recipe::NodeDef;
use serde_json::{Number, Value};

use crate::edit::patch::{array_index, parse_path};
use crate::{SessionError, SessionErrorKind};

/// Parse a CLI definition field assignment into the JSON value accepted by a typed edit.
///
/// Numeric leaves in meters accept `mm`, `cm`, `m`, or `in`. Text fields retain
/// their literal spelling and can be quoted as JSON. Compound values use JSON.
/// The definition determines which variant and field dimensions apply to `path`.
pub fn parse_patch_value(node: &NodeDef, path: &str, input: &str) -> Result<Value, SessionError> {
    let segments = parse_path(path)?;
    let current = serde_json::to_value(node).map_err(invalid)?;
    let operation = super::entries()
        .into_iter()
        .find(|op| current["op"].as_str() == Some(op.name))
        .ok_or_else(|| invalid("unknown definition operation"))?;
    let root = &operation.schema;
    let field = field_at(root, root, Some(&current), &segments)
        .ok_or_else(|| invalid(format!("definition field {path:?} does not exist")))?;
    if is_meter(field)
        && let Some(value) = length(input)?
    {
        return Ok(value);
    }
    let text_only = allows(field, "string")
        && !["array", "object", "integer", "number", "boolean"]
            .into_iter()
            .any(|kind| allows(field, kind));
    if text_only
        && !input.trim_start().starts_with('"')
        && !(input == "null" && allows(field, "null"))
    {
        return Ok(Value::String(input.to_owned()));
    }
    serde_json::from_str(input).map_err(invalid)
}

fn invalid(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRequest, message)
}

fn length(input: &str) -> Result<Option<Value>, SessionError> {
    let input = input.trim();
    let Some((number, factor)) = [("mm", 0.001), ("cm", 0.01), ("in", 0.0254), ("m", 1.0)]
        .into_iter()
        .find_map(|(suffix, factor)| input.strip_suffix(suffix).map(|number| (number, factor)))
    else {
        return Ok(None);
    };
    number
        .trim_end()
        .parse::<f64>()
        .ok()
        .and_then(|value| Number::from_f64(value * factor))
        .map(Value::Number)
        .map(Some)
        .ok_or_else(|| invalid(format!("invalid length {input:?}")))
}

fn field_at<'s>(
    root: &'s Value,
    schema: &'s Value,
    current: Option<&Value>,
    path: &[String],
) -> Option<&'s Value> {
    if let Some(reference) = schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|reference| reference.strip_prefix('#'))
    {
        return field_at(root, root.pointer(reference)?, current, path);
    }
    let Some((first, rest)) = path.split_first() else {
        return Some(schema);
    };
    if let Some(variants) = alternatives(schema) {
        return variants
            .iter()
            .filter(|variant| current.is_none_or(|value| shape_matches(variant, value)))
            .find_map(|variant| field_at(root, variant, current, path));
    }
    match schema.get("type").and_then(Value::as_str)? {
        "array" => {
            let index = array_index(first)?;
            let item = current?.get(index)?;
            field_at(root, schema.get("items")?, Some(item), rest)
        }
        "object" => {
            let child = schema
                .get("properties")
                .and_then(|properties| properties.get(first))
                .or_else(|| {
                    schema
                        .get("additionalProperties")
                        .filter(|schema| schema.is_object())
                })?;
            field_at(
                root,
                child,
                current.and_then(|value| value.get(first)),
                rest,
            )
        }
        _ => None,
    }
}

fn alternatives(schema: &Value) -> Option<&Vec<Value>> {
    schema
        .get("oneOf")
        .or_else(|| schema.get("anyOf"))?
        .as_array()
}

fn shape_matches(schema: &Value, value: &Value) -> bool {
    if let Some(constant) = schema.get("const") {
        return value == constant;
    }
    if schema.get("type").and_then(Value::as_str) == Some("object") {
        let Some(object) = value.as_object() else {
            return false;
        };
        let required = schema.get("required").and_then(Value::as_array);
        return required
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .all(|key| {
                object.get(key).is_some_and(|actual| {
                    schema["properties"][key]
                        .get("const")
                        .is_none_or(|expected| expected == actual)
                })
            });
    }
    if let Some(kind) = schema.get("type").and_then(Value::as_str) {
        return match kind {
            "array" => value.is_array(),
            "boolean" => value.is_boolean(),
            "integer" | "number" => value.is_number(),
            "null" => value.is_null(),
            "string" => value.is_string(),
            _ => false,
        };
    }
    // A reference alone has no local discriminant.
    true
}

fn allows(schema: &Value, kind: &str) -> bool {
    schema.get("type").and_then(Value::as_str) == Some(kind)
        || alternatives(schema)
            .is_some_and(|variants| variants.iter().any(|schema| allows(schema, kind)))
}

fn is_meter(schema: &Value) -> bool {
    schema.get("x-baozi-unit").and_then(Value::as_str) == Some("m")
        || alternatives(schema).is_some_and(|variants| variants.iter().any(is_meter))
}
