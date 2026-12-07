//! BZI surface forms and their projections onto Recipe v1 metadata.

use crate::recipe::metadata::{self, BareNameRule, FieldDescriptor, FieldShape};

use slots::record_field;

mod alignment;
pub(super) mod positional;
mod slots;

pub(super) use alignment::{ALIGN_AXES, align_arguments};
pub(super) use positional::{node_layouts, value_layouts};
pub(super) use slots::{Dimension, PLAIN, Record, Rule};

pub(super) fn positional_node_name(name: &str) -> &str {
    match name {
        "paint" => "paint_material",
        _ => name,
    }
}

pub(super) fn record_literal_tag(record: Record) -> Option<&'static str> {
    match record {
        Record::Placement => Some("root"),
        Record::Profile => Some("profile"),
        Record::Path => Some("path"),
        _ => None,
    }
}

pub(super) fn accepts_literal_tag(record: Record, tag: &str) -> bool {
    record_literal_tag(record) == Some(tag) || (record == Record::Placement && tag == "place")
}

pub(super) fn joint_limit_key(record: Record, key: &str) -> Option<&'static str> {
    match (record, key) {
        (Record::RevoluteLimits, "lower") => Some("lower_deg"),
        (Record::RevoluteLimits, "upper") => Some("upper_deg"),
        (Record::PrismaticLimits, "lower") => Some("lower_m"),
        (Record::PrismaticLimits, "upper") => Some("upper_m"),
        _ => None,
    }
}

pub(super) fn curve_record_alias(record: Option<Record>, tag: &str) -> &str {
    if record == Some(Record::Path) && tag == "arc_path" {
        "arc"
    } else {
        tag
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FlattenedRecord {
    pub(super) outer: &'static FieldDescriptor,
    pub(super) inner: Record,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MixedRecordForms;

impl FlattenedRecord {
    pub(super) fn uses_flat_fields<'a>(
        self,
        keys: impl IntoIterator<Item = &'a str>,
    ) -> Result<bool, MixedRecordForms> {
        let descriptor = metadata::record(self.inner);
        let mut nested = false;
        let mut flat = false;
        for key in keys {
            if key == self.outer.name {
                nested = true;
            } else if descriptor.field(None, key).is_some()
                || descriptor
                    .variants
                    .iter()
                    .any(|variant| variant.field(key).is_some())
            {
                flat = true;
            }
            if nested && flat {
                return Err(MixedRecordForms);
            }
        }
        Ok(flat)
    }
}

pub(super) fn flattened_record(record: Record, variant: Option<&str>) -> Option<FlattenedRecord> {
    let key = match (record, variant) {
        (Record::Placement, _) | (Record::Node, Some("transform")) => "transform",
        (Record::Node, Some("deform")) => "deform",
        _ => return None,
    };
    let outer = record_field(metadata::record(record), variant, key)?;
    let FieldShape::Record(inner) = outer.slot.shape else {
        return None;
    };
    Some(FlattenedRecord { outer, inner })
}

pub(super) fn accepts_inline_shape(record: Record, variant: Option<&str>, key: &str) -> bool {
    matches!(key, "source" | "target" | "child" | "left" | "right")
        && record_field(metadata::record(record), variant, key)
            .is_some_and(|field| field.slot.bare_name == BareNameRule::DefRef)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TransformForm {
    Vector,
    Components,
    Axis(usize),
    VectorOrUniform,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct TransformShortcut {
    pub(super) field: &'static FieldDescriptor,
    single: TransformForm,
}

impl TransformShortcut {
    pub(super) fn form(self, arity: usize) -> Option<TransformForm> {
        match (self.single, arity) {
            (single, 1) => Some(single),
            (TransformForm::Vector | TransformForm::VectorOrUniform, 3) => {
                Some(TransformForm::Components)
            }
            _ => None,
        }
    }

    pub(super) fn vector_rule(self) -> Rule {
        Rule::from_field(self.field, None)
    }

    pub(super) fn component_rule(self) -> Rule {
        self.vector_rule().element()
    }
}

pub(super) fn transform_shortcut(name: &str) -> Option<TransformShortcut> {
    use TransformForm::{Axis, Vector, VectorOrUniform};

    let (key, single) = match name {
        "translate" => ("translate", Vector),
        "rotate" => ("rotate_deg", Vector),
        "rotate_x" => ("rotate_deg", Axis(0)),
        "rotate_y" => ("rotate_deg", Axis(1)),
        "rotate_z" => ("rotate_deg", Axis(2)),
        "scale" => ("scale", VectorOrUniform),
        _ => return None,
    };
    let field = metadata::record(Record::Transform).field(None, key)?;
    Some(TransformShortcut { field, single })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BooleanOperand {
    SingleShape,
    SpliceOrShape,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct BooleanShortcut {
    pub(super) operation: &'static str,
    pub(super) base_required: bool,
}

impl BooleanShortcut {
    pub(super) fn operand(self, index: usize, piped: bool) -> BooleanOperand {
        if self.base_required && index == 0 && !piped {
            BooleanOperand::SingleShape
        } else {
            BooleanOperand::SpliceOrShape
        }
    }

    pub(super) fn engine_rule(self) -> Rule {
        Rule::Record(Record::Node).field_with_sibling("engine", Some("boolean"), |_| None)
    }
}

pub(super) fn boolean_shortcut(name: &str) -> Option<BooleanShortcut> {
    let (operation, base_required) = match name {
        "union" => ("union", false),
        "difference" => ("difference", true),
        "intersect" => ("intersection", false),
        _ => return None,
    };
    Some(BooleanShortcut {
        operation,
        base_required,
    })
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SocketPipe {
    pub(super) target: &'static FieldDescriptor,
    pub(super) gap: Option<&'static FieldDescriptor>,
}

pub(super) fn socket_pipe(op: &str) -> Option<SocketPipe> {
    if !matches!(op, "place_on_top" | "attach_socket") {
        return None;
    }
    let node = metadata::node_op(op)?;
    Some(SocketPipe {
        target: node.field("target")?,
        gap: node.field("gap"),
    })
}

pub(super) fn pipe_input(op: &str) -> Option<&'static FieldDescriptor> {
    if let Some(socket) = socket_pipe(op) {
        return Some(socket.target);
    }
    let op = if transform_shortcut(op).is_some() {
        "transform"
    } else {
        positional_node_name(op)
    };
    if crate::recipe::params::NodeFields::new(op).accepts_source() {
        metadata::node_op(op)?.field("source")
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
