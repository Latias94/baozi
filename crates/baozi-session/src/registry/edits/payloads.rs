use baozi_model::recipe::metadata::{
    self, FieldDescriptor, FieldShape, MarkerPermission, RecordKind,
};
use serde_json::{Value, json};

use crate::registry::Dimension;
use crate::registry::nodes::projection::{field_schema, record_value, slot_schema};
use crate::registry::nodes::schema::{Schema, object_schema};

pub(super) fn record(kind: RecordKind) -> Schema {
    Schema::new(record_value(kind), Dimension::Other)
}

pub(super) fn param_value() -> Schema {
    Schema::new(
        slot_schema(metadata::parameter_override()),
        Dimension::Other,
    )
}

pub(super) fn recipe() -> Schema {
    let object = object_schema(
        metadata::record(RecordKind::RecipeTemplate)
            .fields
            .iter()
            .map(|field| (field.name, field.required, template_field(field))),
    );
    Schema::new(
        json!({"anyOf": [object, {"type": "string"}]}),
        Dimension::Other,
    )
}

fn template_field(field: &FieldDescriptor) -> Value {
    let mut schema = field_schema(field);
    // Raw recipe templates can contain legacy JSON markers. Their positions
    // are checked by the model, not by the canonical record schemas.
    match field.slot.shape {
        FieldShape::Map(item) if item.shape != FieldShape::Record(RecordKind::Parameter) => {
            schema["additionalProperties"] = json!({"type": "object"});
        }
        FieldShape::Array(_) => schema["items"] = json!({"type": "object"}),
        _ if field.slot.marker == MarkerPermission::ScalarValue => {
            schema = json!({"anyOf": [schema, {"type": "object"}]});
        }
        _ => {}
    }
    schema
}
