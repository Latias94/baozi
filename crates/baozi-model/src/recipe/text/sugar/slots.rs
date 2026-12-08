use super::super::types::Dim;
use super::{TextureFactor, bzi_record, place_on_top_field};
use crate::recipe::metadata::{
    BareNameRule, Discriminator, FieldDescriptor, FieldShape, MarkerPermission, RecordDescriptor,
    ScalarWidth, SlotDescriptor, ValueDimension,
};

pub(in crate::recipe::text) use crate::recipe::metadata::RecordKind as Record;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::recipe::text) enum Dimension {
    #[default]
    Other,
    Length,
    Angle,
}

impl From<ValueDimension> for Dimension {
    fn from(dimension: ValueDimension) -> Self {
        match dimension {
            ValueDimension::LengthMeters => Self::Length,
            ValueDimension::AngleDegrees => Self::Angle,
            _ => Self::Other,
        }
    }
}

impl Dimension {
    fn physical(self) -> Option<ValueDimension> {
        match self {
            Self::Length => Some(ValueDimension::LengthMeters),
            Self::Angle => Some(ValueDimension::AngleDegrees),
            Self::Other => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::recipe::text) enum JointMotion {
    Angular,
    Linear,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::recipe::text) enum Rule {
    Value(Dimension),
    Record(Record),
    Parameter(Dim),
    Item(&'static SlotDescriptor),
    Field(&'static FieldDescriptor, ValueDimension),
    Actuator(&'static FieldDescriptor, JointMotion),
    Physical(&'static FieldDescriptor, Dim),
    ParameterQuantity(&'static FieldDescriptor, Dim),
    TextureFactor(TextureFactor),
}

pub(in crate::recipe::text) const PLAIN: Rule = Rule::Value(Dimension::Other);

pub(super) fn record_field(
    record: &'static RecordDescriptor,
    variant: Option<&str>,
    key: &str,
) -> Option<&'static FieldDescriptor> {
    let variant = match record.discriminator {
        Discriminator::None => None,
        _ => variant,
    };
    record.field(variant, key)
}

impl Rule {
    pub(in crate::recipe::text) fn from_field(
        field: &'static FieldDescriptor,
        sibling_value: Option<&str>,
    ) -> Self {
        match field.name {
            "mass_kg" => Self::Physical(field, Dim::MASS),
            "density_kg_m3" => Self::Physical(field, Dim::DENSITY),
            _ => Self::Field(field, field.dimension_with_sibling(sibling_value)),
        }
    }

    pub(in crate::recipe::text) fn in_record(self, parent: Self, variant: Option<&str>) -> Self {
        let Self::Field(field, _) = self else {
            return self;
        };
        let record = parent.record_kind();
        let motion = match (parent, record, variant) {
            (Self::Actuator(_, motion), _, _) => Some(motion),
            (_, Some(Record::KinematicJoint), Some("revolute" | "continuous")) => {
                Some(JointMotion::Angular)
            }
            (_, Some(Record::KinematicJoint), Some("prismatic")) => Some(JointMotion::Linear),
            _ => None,
        };
        let dimension = match (record, field.name) {
            (Some(Record::RevoluteLimits), "effort") => Dim::TORQUE,
            (Some(Record::RevoluteLimits), "velocity") => Dim::ANGULAR_SPEED,
            (Some(Record::PrismaticLimits), "effort") => Dim::FORCE,
            (Some(Record::PrismaticLimits), "velocity") => Dim::SPEED,
            _ => match (motion, field.name) {
                (Some(motion), "actuator") => return Self::Actuator(field, motion),
                (Some(JointMotion::Angular), "armature") => Dim::INERTIA,
                (Some(JointMotion::Angular), "stiffness" | "kp") => Dim::ROTATIONAL_STIFFNESS,
                (Some(JointMotion::Angular), "damping" | "kd") => Dim::ROTATIONAL_DAMPING,
                (Some(JointMotion::Angular), "effort") => Dim::TORQUE,
                (Some(JointMotion::Linear), "armature") => Dim::MASS,
                (Some(JointMotion::Linear), "stiffness" | "kp") => Dim::STIFFNESS,
                (Some(JointMotion::Linear), "damping" | "kd") => Dim::DAMPING,
                (Some(JointMotion::Linear), "effort") => Dim::FORCE,
                _ => return self,
            },
        };
        Self::Physical(field, dimension)
    }

    pub(in crate::recipe::text) fn for_collection(collection: &str) -> Self {
        let rule =
            Self::Record(Record::RecipeTemplate).field_with_sibling(collection, None, |_| None);
        rule.map_value()
            .or_else(|| rule.element_at(0))
            .unwrap_or(PLAIN)
    }

    pub(in crate::recipe::text) fn slot(self) -> Option<SlotDescriptor> {
        match self {
            Self::Record(kind) => Some(SlotDescriptor::for_record(kind)),
            Self::Parameter(_) => Some(SlotDescriptor::for_record(Record::Parameter)),
            Self::Item(slot) => Some(*slot),
            Self::Actuator(field, _)
            | Self::Physical(field, _)
            | Self::ParameterQuantity(field, _) => Some(field.slot),
            Self::Field(field, dimension) => {
                let mut slot = field.slot;
                slot.dimension = dimension;
                // These strings carry text or a path, rather than a Recipe name.
                if slot.bare_name == BareNameRule::TextLiteral
                    && matches!(field.name, "text" | "logical_ref")
                {
                    slot.bare_name = BareNameRule::ValueExpr;
                }
                Some(slot)
            }
            Self::Value(_) | Self::TextureFactor(_) => None,
        }
    }

    pub(in crate::recipe::text) fn descriptor(self) -> Option<&'static FieldDescriptor> {
        match self {
            Self::Field(field, _)
            | Self::Actuator(field, _)
            | Self::Physical(field, _)
            | Self::ParameterQuantity(field, _) => Some(field),
            _ => None,
        }
    }

    pub(in crate::recipe::text) fn is_selector(self) -> bool {
        matches!(
            self.record_kind(),
            Some(Record::FaceSelector | Record::EdgeSelector)
        )
    }

    pub(in crate::recipe::text) fn physical_dim(self) -> Option<Dim> {
        match self {
            Self::Physical(_, dim) | Self::ParameterQuantity(_, dim) => Some(dim),
            _ => None,
        }
    }

    pub(in crate::recipe::text) fn record_kind(self) -> Option<Record> {
        match self.shape() {
            Some(FieldShape::Record(kind)) => Some(kind),
            _ => None,
        }
    }

    pub(in crate::recipe::text) fn record_descriptor(self) -> Option<&'static RecordDescriptor> {
        if self.is_frame_spec() {
            return Some(RecordDescriptor::bzi_frame_spec());
        }
        self.record_kind().map(bzi_record)
    }

    pub(in crate::recipe::text) fn is_frame_spec(self) -> bool {
        self.slot().is_some_and(SlotDescriptor::is_frame_spec)
    }

    pub(in crate::recipe::text) fn tag(self) -> Option<&'static str> {
        match self.record_descriptor()?.discriminator {
            Discriminator::Internal(field) => Some(field.name),
            _ => None,
        }
    }

    pub(in crate::recipe::text) fn external_tag(self) -> bool {
        self.record_descriptor()
            .is_some_and(|record| record.discriminator == Discriminator::External)
    }

    pub(in crate::recipe::text) fn has_default_payload(self, tag: &str) -> bool {
        self.record_kind() == Some(Record::CollisionProxyKind)
            && matches!(tag, "convex_hull" | "convex_decomposition")
    }

    pub(in crate::recipe::text) fn shape(self) -> Option<FieldShape> {
        self.slot().map(|slot| slot.shape)
    }

    pub(in crate::recipe::text) fn value_dimension(self) -> ValueDimension {
        match self {
            Self::Value(dimension) => dimension.physical().unwrap_or(ValueDimension::Other),
            _ => self
                .slot()
                .map_or(ValueDimension::Other, |slot| slot.dimension),
        }
    }

    pub(in crate::recipe::text) fn dimension(self) -> Dimension {
        match self {
            Self::Value(dimension) => dimension,
            _ if self.width().is_some() => self.value_dimension().into(),
            _ => Dimension::Other,
        }
    }

    pub(in crate::recipe::text) fn bare_name(self) -> BareNameRule {
        self.slot()
            .map_or(BareNameRule::ValueExpr, |slot| slot.bare_name)
    }

    pub(in crate::recipe::text) fn marker(self) -> MarkerPermission {
        self.slot()
            .map_or(MarkerPermission::Disallowed, |slot| slot.marker)
    }

    pub(in crate::recipe::text) fn width(self) -> Option<ScalarWidth> {
        match self.shape()? {
            FieldShape::Scalar(width) => Some(width),
            FieldShape::Enum(_) => Some(ScalarWidth::String),
            _ => None,
        }
    }

    pub(in crate::recipe::text) fn required(self) -> bool {
        self.descriptor().is_some_and(|field| field.required)
    }

    pub(in crate::recipe::text) fn element(self) -> Self {
        self.element_at(0).unwrap_or(PLAIN)
    }

    pub(in crate::recipe::text) fn element_at(self, index: usize) -> Option<Self> {
        match self.shape()? {
            FieldShape::FixedArray { length, element } if index < length => {
                Some(Self::Item(element))
            }
            FieldShape::Array(element) => Some(Self::Item(element)),
            _ => None,
        }
    }

    pub(in crate::recipe::text) fn map_value(self) -> Option<Self> {
        match self.shape()? {
            FieldShape::Map(value) => Some(Self::Item(value)),
            _ => None,
        }
    }

    pub(in crate::recipe::text) fn field_with_sibling<'a>(
        self,
        key: &str,
        variant: Option<&str>,
        sibling: impl FnOnce(&[&str]) -> Option<&'a str>,
    ) -> Self {
        let Some(field) = self
            .record_descriptor()
            .and_then(|record| record_field(record, variant, key))
            .or_else(|| place_on_top_field(self.record_kind()?, variant, key))
        else {
            return PLAIN;
        };
        let sibling_value = field
            .dimension_dispatch
            .and_then(|dispatch| sibling(dispatch.sibling_path));
        let rule = Self::from_field(field, sibling_value).in_record(self, variant);
        self.with_parameter_dimension(rule)
    }

    pub(in crate::recipe::text) fn field(self, key: &str, op: &str, amplitude: Dimension) -> Self {
        let Some(record) = self.record_descriptor() else {
            return PLAIN;
        };
        let variant = (!op.is_empty()).then_some(op);
        let field = record_field(record, variant, key)
            .or_else(|| place_on_top_field(self.record_kind()?, variant, key))
            .or_else(|| {
                if variant.is_some() || !matches!(record.discriminator, Discriminator::Internal(_))
                {
                    return None;
                }
                if matches!(self, Self::Parameter(_)) {
                    record.field(Some("float"), key)
                } else {
                    record
                        .variants
                        .iter()
                        .find_map(|variant| variant.field(key))
                }
            });
        let Some(field) = field else {
            return PLAIN;
        };
        let dimension = field
            .dimension_dispatch
            .and_then(|_| amplitude.physical())
            .unwrap_or(field.slot.dimension);
        let rule = match Self::from_field(field, None) {
            Self::Field(..) => Self::Field(field, dimension),
            rule => rule,
        };
        let rule = rule.in_record(self, variant);
        self.with_parameter_dimension(rule)
    }

    fn with_parameter_dimension(self, rule: Self) -> Self {
        if let (Self::Parameter(dimension), Self::Field(field, ValueDimension::Unitless)) =
            (self, rule)
            && field.slot.shape == FieldShape::Scalar(ScalarWidth::F64)
        {
            return match dimension {
                Dim::LENGTH => Self::Field(field, ValueDimension::LengthMeters),
                Dim::ANGLE => Self::Field(field, ValueDimension::AngleDegrees),
                Dim::FLOAT => rule,
                dim => Self::ParameterQuantity(field, dim),
            };
        }
        rule
    }
}
