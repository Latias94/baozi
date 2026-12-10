//! BZI surface forms and their projections onto Recipe v1 metadata.

use crate::recipe::metadata::{
    self, BareNameRule, Discriminator, FieldDescriptor, FieldShape, RecordDescriptor,
    SlotDescriptor, ValueDimension, VariantDescriptor,
};

use super::lexer::Kind;
use super::parser::{Form, Value};
use super::{TextError, TextSpan};
use slots::record_field;

pub(super) mod positional;
mod selectors;
mod slots;
mod texture_factors;

pub(super) use positional::{node_layouts, value_layouts};
pub(super) use selectors::{Selector, Terms, selector_expression};
pub(super) use slots::{Dimension, PLAIN, Record, Rule};
pub(super) use texture_factors::{TextureFactor, texture_factor};

pub(super) fn texture_slot_hint(
    kind: Option<Record>,
    value: &Value,
    source: &str,
) -> Option<String> {
    if kind == Some(Record::TextureSlot)
        && let Form::Scalar(token) = value.kind
        && token.kind == Kind::Ident
        && token.text(source) != "null"
    {
        let name = token.text(source);
        return Some(format!(
            "expected a texture binding record, for example `{{ texture: {name} }}`"
        ));
    }
    None
}

pub(super) fn bzi_record(kind: Record) -> &'static RecordDescriptor {
    RecordDescriptor::bzi_record(kind)
}

pub(super) fn bzi_node_op(name: &str) -> Option<&'static VariantDescriptor> {
    bzi_record(Record::Node).variant(name)
}

pub(super) fn unknown_record_field(kind: Record, variant: Option<&str>, field: &str) -> String {
    match variant {
        Some(name) => format!("unknown field `{field}` in `{name}`"),
        None => format!("unknown field `{field}` in the `{kind:?}` record"),
    }
}

pub(super) fn place_on_top_field(
    record: Record,
    variant: Option<&str>,
    key: &str,
) -> Option<&'static FieldDescriptor> {
    // The text form already accepts the field while the placement model gains support.
    static CENTER_XY: std::sync::LazyLock<FieldDescriptor> =
        std::sync::LazyLock::new(|| FieldDescriptor {
            name: "center_xy",
            default_hint: Some(metadata::DefaultHint::Bool(true)),
            ..*bzi_record(Record::Material)
                .field(None, "double_sided")
                .expect("boolean slot")
        });
    (record == Record::Node && variant == Some("place_on_top") && key == "center_xy")
        .then_some(&CENTER_XY)
        .map(|field| &**field)
}

pub(super) fn enum_message<'a>(
    field: Option<&str>,
    token: &str,
    choices: impl IntoIterator<Item = &'a str>,
) -> String {
    let field = field.map_or_else(String::new, |name| format!(" for `{name}`"));
    let choices = choices.into_iter().collect::<Vec<_>>().join(", ");
    format!("unknown enum token {token:?}{field}. Expected one of {choices}.")
}

pub(super) fn variant_message(
    record: &RecordDescriptor,
    token: &str,
    include: impl Fn(&VariantDescriptor) -> bool,
) -> String {
    let field = match record.discriminator {
        Discriminator::Internal(field) => Some(field.name),
        _ => None,
    };
    let choices = record.variants.iter().filter(|variant| include(variant));
    enum_message(field, token, choices.map(|variant| variant.name))
}

pub(super) fn frame_kind(name: &str) -> Option<&'static str> {
    match name {
        "frame" => Some("explicit"),
        "face_frame" => Some("face"),
        "socket_frame" => Some("socket"),
        "translate_frame" | "rotate_frame" => Some("transform"),
        _ => None,
    }
}

pub(super) fn axis_slot(slot: SlotDescriptor) -> bool {
    matches!(slot.shape, FieldShape::FixedArray { length: 3, element }
        if element.dimension == ValueDimension::Unitless)
}

pub(super) fn frame_field_alias(name: &str) -> &str {
    match name {
        "position" => "origin",
        "forward" => "normal",
        name => name,
    }
}

pub(super) const ALIGN_AXES: [&str; 3] = ["x", "y", "z"];

pub(super) fn is_agnostic_axis(value: &Value, source: &str) -> bool {
    matches!(value.kind, Form::Scalar(token) if token.kind == Kind::Ident && token.text(source) == "agnostic")
}

pub(super) fn signed_axis(value: &Value, source: &str) -> Option<[f64; 3]> {
    let Form::Unary(sign @ (Kind::Plus | Kind::Minus), axis) = &value.kind else {
        return None;
    };
    let Form::Scalar(token) = axis.kind else {
        return None;
    };
    let index = match (token.kind, token.text(source)) {
        (Kind::Ident, "X") => 0,
        (Kind::Ident, "Y") => 1,
        (Kind::Ident, "Z") => 2,
        _ => return None,
    };
    let mut vector = [0.0; 3];
    vector[index] = if *sign == Kind::Minus { -1.0 } else { 1.0 };
    Some(vector)
}

pub(super) fn conditional_stage<'a>(
    stage: &'a Value,
    source: &str,
) -> Result<Option<(&'a Value, &'a Value)>, TextError> {
    if let Form::Call(head, args) = &stage.kind
        && head.text(source) == "when"
    {
        if let [condition, operation] = args.as_slice()
            && !matches!(condition.kind, Form::NamedArg(..))
            && matches!(operation.kind, Form::Call(..) | Form::Tagged(..))
        {
            return Ok(Some((condition, operation)));
        }
        return Err(TextError::coded(
            "bzi.pipe_stage",
            stage.span,
            "`when` expects a boolean condition and a pipe operation",
        ));
    }
    Ok(None)
}

pub(super) fn positional_node_name(name: &str) -> &str {
    match name {
        "paint" => "paint_material",
        "define_sockets" => "socket_frames",
        "linear_pattern" => "array_linear",
        "polar_pattern" => "array_radial",
        _ => name,
    }
}

pub(super) fn record_literal_tag(record: Record) -> Option<&'static str> {
    match record {
        Record::Placement => Some("root"),
        Record::Profile => Some("profile"),
        Record::Path => Some("path"),
        Record::CavityAo => Some("cavity_ao"),
        Record::RigidBody => Some("rigid_body"),
        Record::Transform => Some("transform"),
        _ => None,
    }
}

pub(super) fn accepts_literal_tag(record: Record, tag: &str) -> bool {
    record_literal_tag(record) == Some(tag)
        || (record == Record::Placement && matches!(tag, "place" | "node"))
}

pub(super) fn field_alias(
    record: Record,
    variant: Option<&str>,
    key: &str,
) -> Option<&'static str> {
    let canonical = match (record, variant, key) {
        (Record::RevoluteLimits, _, "lower") => "lower_deg",
        (Record::RevoluteLimits, _, "upper") => "upper_deg",
        (Record::PrismaticLimits, _, "lower") => "lower_m",
        (Record::PrismaticLimits, _, "upper") => "upper_m",
        (Record::RevoluteMimic, _, "offset") => "offset_deg",
        (Record::PrismaticMimic, _, "offset") => "offset_m",
        (Record::RigidBody, _, "mass") => "mass_kg",
        (Record::RigidBody | Record::Material, _, "density") => "density_kg_m3",
        (Record::Transform, _, "rotate") => "rotate_deg",
        (Record::DecalPattern, Some("image" | "svg"), "path")
        | (Record::Texture, Some("external_image" | "external_svg"), "path") => "logical_ref",
        (Record::DecalProjection, _, "width") => "width_m",
        (Record::DecalProjection, _, "height") => "height_m",
        (Record::DecalProjection, _, "max_depth") => "max_depth_m",
        (Record::Node, Some("project_decal"), "lift") => "lift_m",
        (Record::Node, Some("project_decal"), "width") => "width_m",
        (Record::Node, Some("project_decal"), "height") => "height_m",
        (Record::Node, Some("project_decal"), "max_depth") => "max_depth_m",
        (Record::Node, Some("project_decal"), "max_angle") => "max_angle_deg",
        (Record::Node, Some("rotate_frame"), "angle") => "rotate_z_deg",
        (Record::Node, Some("extrude" | "boss_on"), "top_fillet") => "top_fillet_m",
        (Record::Node, Some("extrude"), "bottom_fillet") => "bottom_fillet_m",
        (Record::Path, Some("polyline_3d"), "bend_radius") => "bend_radius_m",
        (Record::Path, _, "twist") | (Record::Attach, Some("socket"), "twist") => "twist_deg",
        (Record::Node, Some("capsule"), "h" | "height") => "cylinder_height",
        (Record::Node, Some("cylinder" | "cone" | "sphere"), "h") => "height",
        (Record::Node, Some("cylinder"), "r") => "radius_bottom",
        (Record::Node, Some("cone" | "sphere" | "capsule"), "r") => "radius",
        (_, _, "angle") => "angle_deg",
        (_, _, "margin") => "margin_m",
        (_, _, "max_distance") => "max_distance_m",
        (_, _, "angle_tol") => "angle_tol_deg",
        (_, _, "angle_threshold") => "angle_threshold_deg",
        _ => return None,
    };
    record_field(bzi_record(record), variant, canonical).map(|field| field.name)
}

pub(super) fn uniform_radius(record: Record, variant: Option<&str>, key: &str) -> bool {
    record == Record::Node && variant == Some("cylinder") && key == "r"
}

pub(super) fn inferred_segments(record: Record, variant: Option<&str>, field: &str) -> bool {
    record == Record::Node
        && matches!(
            (variant, field),
            (Some("cylinder" | "cone" | "revolve"), "segments")
                | (Some("sphere" | "capsule"), "segments_u" | "segments_v")
                | (Some("torus"), "major_segments" | "minor_segments")
        )
}

pub(super) fn record_tag_alias(record: Option<Record>, tag: &str) -> &str {
    match (record, tag) {
        (Some(Record::Path), "arc_path") => "arc",
        (Some(Record::Texture), "image") => "external_image",
        (Some(Record::Texture), "svg") => "external_svg",
        _ => tag,
    }
}

pub(super) fn path_constructor(name: &str) -> Option<positional::NamedCall> {
    match name {
        "polyline_3d" | "arc_path" | "cubic_bezier" | "catmull_rom" => {
            value_layouts(Record::Path, name)
        }
        _ => None,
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
        let descriptor = bzi_record(self.inner);
        let mut nested = false;
        let mut flat = false;
        for key in keys {
            if key == self.outer.name {
                nested = true;
            } else if descriptor.field(None, key).is_some()
                || field_alias(self.inner, None, key).is_some()
                || descriptor.variants.iter().any(|variant| {
                    variant.field(key).is_some()
                        || field_alias(self.inner, Some(variant.name), key).is_some()
                })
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
    let outer = record_field(bzi_record(record), variant, key)?;
    let FieldShape::Record(inner) = outer.slot.shape else {
        return None;
    };
    Some(FlattenedRecord { outer, inner })
}

pub(super) fn invalid_deform_anchor(span: TextSpan) -> TextError {
    TextError::coded(
        "bzi.invalid_deform_anchor",
        span,
        "`anchor` must be `start` or `center`",
    )
}

pub(super) fn deform_anchor_variant(
    kind: Option<&str>,
    anchor: &str,
    span: TextSpan,
) -> Result<Option<&'static str>, TextError> {
    match (kind, anchor) {
        (Some("bend"), "center") => Ok(Some("bend_centered")),
        (Some("bend"), "start") | (Some("bend_centered"), "center") => Ok(None),
        (Some("bend_centered"), "start") => Err(TextError::coded(
            "bzi.invalid_deform_anchor",
            span,
            "`kind: bend_centered` requires `anchor: center` if an anchor is specified",
        )),
        (_, "start" | "center") => Err(TextError::coded(
            "bzi.invalid_deform_anchor",
            span,
            "`anchor` is only allowed with `kind: bend` or `kind: bend_centered`",
        )),
        _ => Err(invalid_deform_anchor(span)),
    }
}

pub(super) fn accepts_inline_shape(record: Record, variant: Option<&str>, key: &str) -> bool {
    matches!(key, "source" | "target" | "child" | "left" | "right")
        && record_field(bzi_record(record), variant, key)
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

pub(super) fn socket_gap_field(
    record: Record,
    variant: Option<&str>,
    key: &str,
) -> Option<&'static FieldDescriptor> {
    if (record, variant, key) == (Record::Node, Some("attach_socket"), "gap") {
        bzi_record(Record::Attach).field(Some("socket"), key)
    } else {
        None
    }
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
    if crate::recipe::params::NodeFields::new(op).accepts_source()
        || matches!(op, "cut_on" | "boss_on" | "socket_frames")
    {
        bzi_node_op(op)?.field("source")
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
