use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::registry::{Dimension, Field, Operation};

pub(in crate::registry) type Definitions = Map<String, Value>;

pub(in crate::registry) struct Schema {
    pub(super) json: Value,
    dimension: Dimension,
    nullable: bool,
    values: &'static [&'static str],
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
            values: &[],
        }
    }

    pub(super) fn with_keyword(mut self, keyword: &str, value: Value) -> Self {
        self.json[keyword] = value;
        self
    }

    pub(in crate::registry) fn defaulted(self, value: Value) -> Self {
        self.with_keyword("default", value)
    }

    pub(in crate::registry) fn into_json(self) -> Value {
        self.json
    }
}

impl Property {
    pub(super) fn metadata_at(&self, path: &'static str) -> Field {
        Field {
            path,
            dimension: self.schema.dimension,
            required: self.required,
            nullable: self.schema.nullable,
            values: self.schema.values,
        }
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

pub(in crate::registry) fn meters() -> Schema {
    Schema::new(
        json!({"type": "number", "x-baozi-unit": "m"}),
        Dimension::LengthMeters,
    )
}

pub(in crate::registry) fn degrees() -> Schema {
    Schema::new(
        json!({"type": "number", "x-baozi-unit": "deg"}),
        Dimension::AngleDegrees,
    )
}

pub(in crate::registry) fn scalar() -> Schema {
    Schema::new(
        json!({"type": "number", "x-baozi-unit": "unitless"}),
        Dimension::Unitless,
    )
}

pub(in crate::registry) fn count() -> Schema {
    integer(usize::MAX as u64)
}

pub(in crate::registry) fn u32_count() -> Schema {
    integer(u64::from(u32::MAX))
}

pub(in crate::registry) fn integer(max: u64) -> Schema {
    Schema::new(
        json!({"type": "integer", "minimum": 0, "maximum": max}),
        Dimension::Count,
    )
}

pub(in crate::registry) fn choice(values: &'static [&'static str]) -> Schema {
    let mut schema = Schema::new(json!({"type": "string", "enum": values}), Dimension::Text);
    schema.values = values;
    schema
}

pub(in crate::registry) fn literal(value: &'static str) -> Schema {
    Schema::new(json!({"type": "string", "const": value}), Dimension::Text)
}

pub(in crate::registry) fn nullable(schema: Schema) -> Schema {
    Schema {
        json: json!({"anyOf": [schema.json, {"type": "null"}]}),
        nullable: true,
        ..schema
    }
}

pub(in crate::registry) fn array(items: Schema) -> Schema {
    Schema::new(
        json!({"type": "array", "items": items.json}),
        items.dimension,
    )
}

pub(in crate::registry) fn vector(length: usize, items: Schema) -> Schema {
    let mut schema = array(items);
    schema.json["minItems"] = json!(length);
    schema.json["maxItems"] = json!(length);
    schema
}

pub(in crate::registry) fn map(items: Schema) -> Schema {
    Schema::new(
        json!({"type": "object", "additionalProperties": items.json}),
        Dimension::Other,
    )
}

pub(in crate::registry) fn one_of(variants: impl IntoIterator<Item = Schema>) -> Schema {
    let variants: Vec<_> = variants.into_iter().map(Schema::into_json).collect();
    Schema::new(json!({"oneOf": variants}), Dimension::Other)
}

pub(in crate::registry) fn reference(name: &str) -> Schema {
    Schema::new(json!({"$ref": format!("#/$defs/{name}")}), Dimension::Other)
}

pub(in crate::registry) fn object(properties: impl IntoIterator<Item = Property>) -> Schema {
    let mut required = Vec::new();
    let mut fields = Map::new();
    for property in properties {
        if property.required {
            required.push(property.name);
        }
        fields.insert(property.name.to_owned(), property.schema.json);
    }
    Schema::new(
        json!({
            "type": "object", "additionalProperties": false,
            "required": required, "properties": fields,
        }),
        Dimension::Other,
    )
}

pub(in crate::registry) fn tagged(
    tag: &'static str,
    name: &'static str,
    fields: impl IntoIterator<Item = Property>,
) -> Schema {
    object(std::iter::once(req(tag, literal(name))).chain(fields))
}

pub(in crate::registry) fn entry(
    name: &'static str,
    description: &'static str,
    fields: Vec<Property>,
    example: Value,
    definitions: &Definitions,
) -> Operation {
    let metadata = fields
        .iter()
        .map(|field| field.metadata_at(field.name))
        .collect();
    let mut schema = tagged("op", name, fields).json;
    attach_definitions(&mut schema, definitions);
    let mut example = example;
    example["op"] = json!(name);
    Operation {
        name,
        description,
        schema,
        fields: metadata,
        example,
    }
}

fn attach_definitions(schema: &mut Value, definitions: &Definitions) {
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
