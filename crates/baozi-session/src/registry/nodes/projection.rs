use std::collections::BTreeMap;
use std::ops::Bound;

use baozi_model::recipe::metadata::{
    self, DefaultHint, Discriminator, FieldDescriptor, FieldShape, MutualExclusionGroup,
    RecordDescriptor, RecordKind, ScalarWidth, SlotDescriptor, ValueConstraint, ValueDimension,
    VariantDescriptor,
};
use serde_json::{Value, json};

use super::schema::{Definitions, nullable_value, object_schema};
use crate::registry::Dimension;

pub(in crate::registry) fn definitions() -> Definitions {
    metadata::record_kinds()
        .iter()
        .filter_map(|&kind| Some((definition_name(kind)?.into(), record_schema(kind))))
        .collect()
}

fn definition_name(kind: RecordKind) -> Option<&'static str> {
    use RecordKind::*;
    Some(match kind {
        Node => "node",
        Placement => "placement",
        Transform => "transform",
        Profile => "profile",
        FaceFeatureOp => "face_feature_op",
        Path => "path",
        LoftSection => "loft_section",
        SkeletonHullNode => "skeleton_hull_node",
        Deform => "deform",
        NormalTransferMode => "normal_transfer_mode",
        FaceSelector => "face_selector",
        EdgeSelector => "edge_selector",
        Crease => "crease",
        Assertion => "assertion",
        SocketDef => "socket",
        SocketRef => "socket_ref",
        Attach => "attachment",
        Texture => "texture",
        TextureSlot => "texture_slot",
        HeightSource => "height_source",
        EdgeWear => "edge_wear",
        CavityAo => "cavity_ao",
        RoughnessNoise => "roughness_noise",
        DecalProjection => "decal_projection",
        DecalPattern => "decal_pattern",
        Material => "material",
        Skeleton => "skeleton",
        Skin => "skin",
        Weights => "weights",
        Animation => "animation",
        Motion => "motion",
        _ => return None,
    })
}

pub(in crate::registry) fn record_value(kind: RecordKind) -> Value {
    match definition_name(kind) {
        Some(name) => json!({"$ref": format!("#/$defs/{name}")}),
        None => record_schema(kind),
    }
}

fn record_schema(kind: RecordKind) -> Value {
    let record = metadata::record(kind);
    match record.discriminator {
        Discriminator::None => fields_schema(None, record.fields.iter()),
        Discriminator::Internal(tag) => {
            let untagged = record
                .untagged_fields
                .map(|fields| fields_schema(None, record.fields.iter().chain(fields)));
            let variants: Vec<_> = untagged
                .into_iter()
                .chain(
                    record
                        .variants
                        .iter()
                        .map(|variant| internal_variant(record, tag, variant)),
                )
                .collect();
            json!({"oneOf": variants})
        }
        Discriminator::External => {
            let mut variants = Vec::new();
            for group in record
                .variants
                .chunk_by(|first, second| first.fields.is_empty() == second.fields.is_empty())
            {
                match group {
                    [variant] if variant.fields.is_empty() => variants.push(literal(variant.name)),
                    [first, ..] if first.fields.is_empty() => {
                        let names: Vec<_> = group.iter().map(|variant| variant.name).collect();
                        variants.push(json!({"type": "string", "enum": names}));
                    }
                    _ => variants.extend(
                        group
                            .iter()
                            .map(|variant| fields_schema(None, variant.fields.iter())),
                    ),
                }
            }
            json!({"oneOf": variants})
        }
        _ => json!({"not": {}}),
    }
}

pub(super) fn internal_variant(
    record: &RecordDescriptor,
    tag: &FieldDescriptor,
    variant: &VariantDescriptor,
) -> Value {
    fields_schema(
        Some((
            tag.name,
            tag.required || record.untagged_fields.is_some(),
            literal(variant.name),
        )),
        record.fields.iter().chain(variant.fields),
    )
}

fn literal(name: &str) -> Value {
    json!({"type": "string", "const": name})
}

fn fields_schema<'a>(
    tag: Option<(&str, bool, Value)>,
    fields: impl Iterator<Item = &'a FieldDescriptor>,
) -> Value {
    let mut groups = BTreeMap::<_, Vec<Value>>::new();
    let mut all_of = Vec::new();
    let mut schema = object_schema(tag.into_iter().chain(fields.map(|field| {
        let name = field.name;
        if let Some(group) = field.mutual_exclusion_group {
            groups.entry(group).or_default().push(json!({
                "required": [name], "properties": {(name): {"not": {"type": "null"}}}
            }));
        }
        if let Some(dispatch) = field.dimension_dispatch {
            all_of.extend(dispatch.cases.iter().filter_map(|&(sibling, dimension)| {
                Some(json!({
                    "if": sibling_matches(dispatch.sibling_path, sibling),
                    "then": {"properties": {(name): {"x-baozi-unit": unit(dimension)?}}}
                }))
            }));
        }
        (name, field.required, field_schema(field))
    })));
    for (group, choices) in groups {
        match group {
            MutualExclusionGroup::ExactlyOne(_) => all_of.push(json!({"oneOf": choices})),
            MutualExclusionGroup::AtMostOne(_) => {
                for (index, first) in choices.iter().enumerate() {
                    for second in &choices[index + 1..] {
                        all_of.push(json!({"not": {"allOf": [first, second]}}));
                    }
                }
            }
            MutualExclusionGroup::AtLeastOne(_) if schema.get("anyOf").is_none() => {
                schema["anyOf"] = json!(choices);
            }
            MutualExclusionGroup::AtLeastOne(_) => all_of.push(json!({"anyOf": choices})),
            _ => return json!({"not": {}}),
        }
    }
    if !all_of.is_empty() {
        schema["allOf"] = json!(all_of);
    }
    schema
}

fn sibling_matches(path: &[&str], value: &str) -> Value {
    path.iter().rev().fold(
        literal(value),
        |child, &key| json!({"required": [key], "properties": {(key): child}}),
    )
}

pub(in crate::registry) fn field_schema(field: &FieldDescriptor) -> Value {
    let mut schema = slot_schema(&field.slot);
    if field.nullable && field.slot.shape != FieldShape::Null {
        schema = nullable_value(schema);
    }
    if let Some(default) = field.default_hint.and_then(default_value) {
        schema["default"] = default;
    }
    schema
}

fn default_value(default: DefaultHint) -> Option<Value> {
    Some(match default {
        DefaultHint::Null => Value::Null,
        DefaultHint::Bool(value) => json!(value),
        DefaultHint::Unsigned(value) => json!(value),
        DefaultHint::Float(value) => json!(value),
        DefaultHint::String(value) => json!(value),
        DefaultHint::Vector(value) => json!(value),
        DefaultHint::EmptyArray => json!([]),
        DefaultHint::EmptyObject => json!({}),
        _ => return None,
    })
}

pub(in crate::registry) fn slot_schema(slot: &SlotDescriptor) -> Value {
    let mut schema = match slot.shape {
        FieldShape::Null => json!({"type": "null"}),
        FieldShape::Scalar(width) => scalar_schema(width, slot.dimension),
        FieldShape::Enum(values) => json!({"type": "string", "enum": values}),
        FieldShape::FixedArray { length, element } => json!({
            "type": "array", "minItems": length, "maxItems": length, "items": slot_schema(element)
        }),
        FieldShape::Array(item) => json!({"type": "array", "items": slot_schema(item)}),
        FieldShape::Map(item) => {
            json!({"type": "object", "additionalProperties": slot_schema(item)})
        }
        FieldShape::Record(kind) => record_value(kind),
        FieldShape::AnyOf(slots) => {
            let variants: Vec<_> = slots.iter().map(slot_schema).collect();
            json!({"anyOf": variants})
        }
        _ => return json!({"not": {}}),
    };
    match slot.constraint {
        ValueConstraint::None => {}
        ValueConstraint::UnsignedConstant(value) => {
            schema = json!({"type": "integer", "const": value});
        }
        ValueConstraint::Number {
            min,
            max,
            allow_zero,
        } => {
            let mut interval = json!({});
            let bounds = if allow_zero {
                &mut interval
            } else {
                &mut schema
            };
            match min {
                Bound::Included(value) => bounds["minimum"] = json!(value),
                Bound::Excluded(value) => bounds["exclusiveMinimum"] = json!(value),
                Bound::Unbounded => {}
            }
            match max {
                Bound::Included(value) => bounds["maximum"] = json!(value),
                Bound::Excluded(value) => bounds["exclusiveMaximum"] = json!(value),
                Bound::Unbounded => {}
            }
            if allow_zero {
                schema["anyOf"] = json!([{"const": 0}, interval]);
            }
        }
        ValueConstraint::ArrayLength { min, max } => {
            schema["minItems"] = json!(min);
            schema["maxItems"] = json!(max);
        }
        _ => return json!({"not": {}}),
    }
    if let Some(description) = slot.description {
        schema["description"] = json!(description);
    }
    schema
}

fn scalar_schema(width: ScalarWidth, dimension: ValueDimension) -> Value {
    let integer = |max: u64| json!({"type": "integer", "minimum": 0, "maximum": max});
    match width {
        ScalarWidth::F64 | ScalarWidth::F32 => {
            let mut schema = json!({"type": "number"});
            if let Some(unit) = unit(dimension) {
                schema["x-baozi-unit"] = json!(unit);
            }
            schema
        }
        ScalarWidth::U32 => integer(u64::from(u32::MAX)),
        ScalarWidth::Usize => integer(usize::MAX as u64),
        ScalarWidth::U64 => integer(u64::MAX),
        ScalarWidth::I64 => json!({"type": "integer", "minimum": i64::MIN, "maximum": i64::MAX}),
        ScalarWidth::Bool => json!({"type": "boolean"}),
        ScalarWidth::String => json!({"type": "string"}),
        _ => json!({"not": {}}),
    }
}

fn unit(dimension: ValueDimension) -> Option<&'static str> {
    match dimension {
        ValueDimension::LengthMeters => Some("m"),
        ValueDimension::AngleDegrees => Some("deg"),
        ValueDimension::AreaSquareMeters => Some("m²"),
        ValueDimension::Seconds => Some("s"),
        ValueDimension::Unitless => Some("unitless"),
        _ => None,
    }
}

pub(in crate::registry) fn public_dimension(dimension: ValueDimension) -> Dimension {
    match dimension {
        ValueDimension::LengthMeters => Dimension::LengthMeters,
        ValueDimension::AngleDegrees => Dimension::AngleDegrees,
        ValueDimension::Unitless => Dimension::Unitless,
        ValueDimension::Count => Dimension::Count,
        ValueDimension::Text => Dimension::Text,
        ValueDimension::Boolean => Dimension::Boolean,
        _ => Dimension::Other,
    }
}
