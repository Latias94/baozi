use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::registry::{Dimension, Field, Operation};

pub(in crate::registry) type Definitions = Map<String, Value>;

pub(in crate::registry) struct Schema {
    json: Value,
    dimension: Dimension,
    nullable: bool,
}

pub(in crate::registry) struct Property {
    name: &'static str,
    schema: Schema,
    required: bool,
}

impl Schema {
    pub(in crate::registry) fn new(json: Value, dimension: Dimension) -> Self {
        Self {
            json,
            dimension,
            nullable: false,
        }
    }

    pub(in crate::registry) fn defaulted(mut self, value: Value) -> Self {
        self.json["default"] = value;
        self
    }
}

pub(in crate::registry) fn req(name: &'static str, schema: Schema) -> Property {
    Property {
        name,
        schema,
        required: true,
    }
}

pub(in crate::registry) fn opt(name: &'static str, schema: Schema) -> Property {
    Property {
        name,
        schema,
        required: false,
    }
}

pub(in crate::registry) fn text() -> Schema {
    Schema::new(json!({"type": "string"}), Dimension::Text)
}

pub(in crate::registry) fn boolean() -> Schema {
    Schema::new(json!({"type": "boolean"}), Dimension::Boolean)
}

pub(in crate::registry) fn count() -> Schema {
    Schema::new(
        json!({"type": "integer", "minimum": 0, "maximum": usize::MAX}),
        Dimension::Count,
    )
}

pub(in crate::registry) fn nullable(schema: Schema) -> Schema {
    Schema {
        json: nullable_value(schema.json),
        nullable: true,
        ..schema
    }
}

pub(in crate::registry) fn nullable_value(schema: Value) -> Value {
    json!({"anyOf": [schema, {"type": "null"}]})
}

pub(in crate::registry) fn map(items: Schema) -> Schema {
    Schema::new(
        json!({"type": "object", "additionalProperties": items.json}),
        Dimension::Other,
    )
}

pub(in crate::registry) fn object_schema<'a>(
    properties: impl IntoIterator<Item = (&'a str, bool, Value)>,
) -> Value {
    let mut required = Vec::new();
    let mut fields = Map::new();
    for (name, is_required, schema) in properties {
        if is_required {
            required.push(name);
        }
        fields.insert(name.to_owned(), schema);
    }
    json!({
        "type": "object", "additionalProperties": false,
        "required": required, "properties": fields,
    })
}

pub(in crate::registry) fn entry(
    name: &'static str,
    description: &'static str,
    fields: Vec<Property>,
    mut example: Value,
    definitions: &Definitions,
) -> Operation {
    let metadata = fields
        .iter()
        .map(|field| Field {
            path: field.name,
            dimension: field.schema.dimension,
            required: field.required,
            nullable: field.schema.nullable,
            values: &[],
        })
        .collect();
    let mut schema = object_schema(
        std::iter::once(("op", true, json!({"type": "string", "const": name}))).chain(
            fields
                .into_iter()
                .map(|field| (field.name, field.required, field.schema.json)),
        ),
    );
    attach_definitions(&mut schema, definitions);
    example["op"] = json!(name);
    Operation {
        name,
        description,
        schema,
        fields: metadata,
        example,
    }
}

pub(super) fn attach_definitions(schema: &mut Value, definitions: &Definitions) {
    fn needed<'a>(value: &'a Value, names: &mut BTreeSet<&'a str>) {
        match value {
            Value::Object(properties) => {
                if let Some(name) = properties
                    .get("$ref")
                    .and_then(Value::as_str)
                    .and_then(|text| text.strip_prefix("#/$defs/"))
                {
                    names.insert(name);
                }
                for value in properties.values() {
                    needed(value, names);
                }
            }
            Value::Array(values) => {
                for value in values {
                    needed(value, names);
                }
            }
            _ => {}
        }
    }

    let mut resolved = Map::new();
    let mut names = BTreeSet::new();
    needed(schema, &mut names);
    while let Some(name) = names.pop_first() {
        if !resolved.contains_key(name) {
            let definition = &definitions[name];
            needed(definition, &mut names);
            resolved.insert(name.to_owned(), definition.clone());
        }
    }
    if !resolved.is_empty() {
        schema["$defs"] = Value::Object(resolved);
    }
}
