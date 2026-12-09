use baozi_model::recipe::NodeDef;
use baozi_model::recipe::metadata::{
    self, Discriminator, FieldDescriptor, FieldShape, RecordDescriptor, RecordKind, ScalarWidth,
    SlotDescriptor, ValueDimension,
};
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
    let field = record_at(
        metadata::record(RecordKind::Node),
        Some(&current),
        &segments,
    )
    .ok_or_else(|| invalid(format!("definition field {path:?} does not exist")))?;
    if field.dimension == ValueDimension::LengthMeters
        && matches!(
            field.shape,
            FieldShape::Scalar(ScalarWidth::F32 | ScalarWidth::F64)
        )
        && let Some(value) = length(input)?
    {
        return Ok(value);
    }
    if matches!(
        field.shape,
        FieldShape::Scalar(ScalarWidth::String) | FieldShape::Enum(_)
    ) && !input.trim_start().starts_with('"')
        && !(input == "null" && field.nullable)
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

struct PatchSlot {
    shape: FieldShape,
    dimension: ValueDimension,
    nullable: bool,
}

fn record_at(
    record: &RecordDescriptor,
    current: Option<&Value>,
    path: &[String],
) -> Option<PatchSlot> {
    let (name, rest) = path.split_first()?;
    match record.discriminator {
        Discriminator::None => field_at(record.field(None, name)?, current, rest),
        Discriminator::Internal(tag) => match current {
            Some(value) => {
                let variant = value.get(tag.name).and_then(Value::as_str);
                if tag.required && variant.is_none() {
                    return None;
                }
                field_at(record.field(variant, name)?, current, rest)
            }
            None => record
                .variants
                .iter()
                .find_map(|variant| field_at(record.field(Some(variant.name), name)?, None, rest)),
        },
        Discriminator::External => {
            if current.is_some_and(|value| value.get(name).is_none()) {
                return None;
            }
            field_at(record.field(None, name)?, current, rest)
        }
        _ => None,
    }
}

fn field_at(field: &FieldDescriptor, parent: Option<&Value>, rest: &[String]) -> Option<PatchSlot> {
    if rest.is_empty() {
        let sibling = field.dimension_dispatch.and_then(|dispatch| {
            dispatch
                .sibling_path
                .iter()
                .try_fold(parent?, |value, &key| value.get(key))?
                .as_str()
        });
        return Some(PatchSlot {
            shape: field.slot.shape,
            dimension: field.dimension_with_sibling(sibling),
            nullable: field.nullable,
        });
    }
    let current = parent.and_then(|value| value.get(field.name));
    if field.nullable && current.is_some_and(Value::is_null) {
        return None;
    }
    slot_at(&field.slot, current, rest)
}

fn slot_at(slot: &SlotDescriptor, current: Option<&Value>, path: &[String]) -> Option<PatchSlot> {
    let Some((name, rest)) = path.split_first() else {
        return Some(PatchSlot {
            shape: slot.shape,
            dimension: slot.dimension,
            nullable: false,
        });
    };
    match slot.shape {
        FieldShape::Record(kind) => record_at(metadata::record(kind), current, path),
        FieldShape::FixedArray { element, .. } | FieldShape::Array(element) => {
            let item = current?.as_array()?.get(array_index(name)?)?;
            slot_at(element, Some(item), rest)
        }
        FieldShape::Map(item) => slot_at(item, current.and_then(|value| value.get(name)), rest),
        _ => None,
    }
}
