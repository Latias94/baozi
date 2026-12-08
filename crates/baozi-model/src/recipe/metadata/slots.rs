use std::ops::Bound;

use super::BareNameRule::{self, DefRef, EnumToken, MaterialRef, TextLiteral, ValueExpr};
use super::MarkerPermission::{self, Disallowed, LeafOnly, ScalarValue, WholeValueStringOnly};
use super::ValueDimension::{self, Boolean, Count, Other, Text, Unitless};
use super::{
    DefaultHint, DimensionDispatch, Discriminator, FieldDescriptor, FieldShape,
    MutualExclusionGroup, RecordDescriptor, RecordKind, ScalarWidth, Shape, SlotDescriptor,
    ValueConstraint, VariantDescriptor,
};

pub(super) const F64: SlotDescriptor = numeric(ScalarWidth::F64, Unitless);
pub(super) const F32: SlotDescriptor = numeric(ScalarWidth::F32, Unitless);
pub(super) const U32: SlotDescriptor = numeric(ScalarWidth::U32, Count);
pub(super) const USIZE: SlotDescriptor = numeric(ScalarWidth::Usize, Count);
pub(super) const I64: SlotDescriptor = numeric(ScalarWidth::I64, Count);
pub(super) const U64: SlotDescriptor = numeric(ScalarWidth::U64, Count);
pub(super) const BOOL: SlotDescriptor = SlotDescriptor::new(
    FieldShape::Scalar(ScalarWidth::Bool),
    Boolean,
    ValueExpr,
    ScalarValue,
);
pub(super) const STRING: SlotDescriptor = SlotDescriptor::new(
    FieldShape::Scalar(ScalarWidth::String),
    Text,
    TextLiteral,
    ScalarValue,
);
pub(super) const NULL: SlotDescriptor =
    SlotDescriptor::new(FieldShape::Null, Other, ValueExpr, Disallowed);
pub(super) const DEF_REF: SlotDescriptor = STRING.with_bare_name(DefRef);
pub(super) const MATERIAL_REF: SlotDescriptor = STRING.with_bare_name(MaterialRef);
pub(super) const AXIS: SlotDescriptor = tokens(&["x", "y", "z"]);
pub(super) const ENGINE: SlotDescriptor = tokens(&["auto", "exact", "robust"]);
pub(super) const METERS: SlotDescriptor = numeric(ScalarWidth::F64, ValueDimension::LengthMeters);
pub(super) const DEGREES: SlotDescriptor = numeric(ScalarWidth::F64, ValueDimension::AngleDegrees);

pub(super) const VEC3: SlotDescriptor = fixed(3, &F64);
pub(super) const LENGTH2: SlotDescriptor = fixed(2, &METERS);
pub(super) const LENGTH3: SlotDescriptor = fixed(3, &METERS);
pub(super) const LENGTH_PAIRS: SlotDescriptor = array(&LENGTH2);
pub(super) const FRAME_SPEC: SlotDescriptor =
    SlotDescriptor::new(FieldShape::AnyOf(&[]), Other, ValueExpr, Disallowed);

impl SlotDescriptor {
    pub(crate) fn is_frame_spec(self) -> bool {
        self == FRAME_SPEC
    }

    const fn new(
        shape: FieldShape,
        dimension: ValueDimension,
        bare_name: BareNameRule,
        marker: MarkerPermission,
    ) -> Self {
        Self {
            shape,
            dimension,
            bare_name,
            marker,
            constraint: ValueConstraint::None,
            description: None,
            resolve_part_shape_name: false,
            template_shape: Shape::for_slot(shape, marker),
        }
    }

    /// Returns the shape and bare-name and marker rules for a record used as a value.
    pub const fn for_record(kind: RecordKind) -> Self {
        let (bare_name, marker) = match kind {
            RecordKind::FaceSelector
            | RecordKind::EdgeSelector
            | RecordKind::Assertion
            | RecordKind::CollisionProxyKind => (EnumToken, WholeValueStringOnly),
            RecordKind::RootTarget => (EnumToken, Disallowed),
            RecordKind::ExistingRootTarget
            | RecordKind::TypedParamValue
            | RecordKind::CompileProfile
            | RecordKind::Parameter => (ValueExpr, Disallowed),
            _ => (ValueExpr, LeafOnly),
        };
        Self::new(FieldShape::Record(kind), Other, bare_name, marker)
    }

    /// Returns the resolver's view, where serde checks collection lengths and enum tokens.
    pub(in crate::recipe) const fn template_shape(&self) -> Shape {
        self.template_shape
    }

    pub(super) const fn with_bare_name(mut self, bare_name: BareNameRule) -> Self {
        self.bare_name = bare_name;
        self
    }

    pub(super) const fn literal(mut self) -> Self {
        self.marker = Disallowed;
        self.template_shape = Shape::Literal;
        self
    }

    pub(super) const fn with_constraint(mut self, constraint: ValueConstraint) -> Self {
        self.constraint = constraint;
        self
    }

    pub(super) const fn with_description(mut self, description: &'static str) -> Self {
        self.description = Some(description);
        self
    }

    pub(super) const fn number_range(self, min: Bound<f64>, max: Bound<f64>) -> Self {
        self.with_constraint(ValueConstraint::Number {
            min,
            max,
            allow_zero: false,
        })
    }
}

pub(super) const fn rec(kind: RecordKind) -> SlotDescriptor {
    SlotDescriptor::for_record(kind)
}

pub(super) const fn numeric(width: ScalarWidth, dimension: ValueDimension) -> SlotDescriptor {
    SlotDescriptor::new(FieldShape::Scalar(width), dimension, ValueExpr, ScalarValue)
}

pub(super) const fn tokens(values: &'static [&'static str]) -> SlotDescriptor {
    SlotDescriptor::new(FieldShape::Enum(values), Text, EnumToken, ScalarValue)
}

pub(super) const fn fixed(length: usize, element: &'static SlotDescriptor) -> SlotDescriptor {
    SlotDescriptor::new(
        FieldShape::FixedArray { length, element },
        element.dimension,
        ValueExpr,
        LeafOnly,
    )
}

pub(super) const fn array(element: &'static SlotDescriptor) -> SlotDescriptor {
    SlotDescriptor::new(
        FieldShape::Array(element),
        element.dimension,
        ValueExpr,
        LeafOnly,
    )
}

pub(super) const fn map(value: &'static SlotDescriptor) -> SlotDescriptor {
    SlotDescriptor::new(FieldShape::Map(value), Other, ValueExpr, LeafOnly)
}

pub(super) const fn any_of(slots: &'static [SlotDescriptor]) -> SlotDescriptor {
    SlotDescriptor::new(FieldShape::AnyOf(slots), Other, ValueExpr, Disallowed)
}

pub(super) const fn req(name: &'static str, slot: SlotDescriptor) -> FieldDescriptor {
    FieldDescriptor {
        name,
        slot,
        required: true,
        nullable: false,
        default_hint: None,
        mutual_exclusion_group: None,
        dimension_dispatch: None,
    }
}

pub(super) const fn opt(
    name: &'static str,
    slot: SlotDescriptor,
    default: DefaultHint,
) -> FieldDescriptor {
    FieldDescriptor {
        required: false,
        default_hint: Some(default),
        ..req(name, slot)
    }
}

pub(super) const fn nullable(name: &'static str, slot: SlotDescriptor) -> FieldDescriptor {
    FieldDescriptor {
        nullable: true,
        ..opt(name, slot, DefaultHint::Null)
    }
}

impl FieldDescriptor {
    pub(super) const fn exactly_one(mut self, group: &'static str) -> Self {
        self.mutual_exclusion_group = Some(MutualExclusionGroup::ExactlyOne(group));
        self
    }

    pub(super) const fn at_least_one(mut self, group: &'static str) -> Self {
        self.mutual_exclusion_group = Some(MutualExclusionGroup::AtLeastOne(group));
        self
    }

    pub(super) const fn at_most_one(mut self, group: &'static str) -> Self {
        self.mutual_exclusion_group = Some(MutualExclusionGroup::AtMostOne(group));
        self
    }

    pub(super) const fn with_dispatch(mut self, dispatch: DimensionDispatch) -> Self {
        self.dimension_dispatch = Some(dispatch);
        self
    }
}

impl VariantDescriptor {
    pub(super) const fn new(name: &'static str, fields: &'static [FieldDescriptor]) -> Self {
        Self { name, fields }
    }
}

impl RecordDescriptor {
    pub(super) const fn plain(fields: &'static [FieldDescriptor]) -> Self {
        Self {
            discriminator: Discriminator::None,
            fields,
            variants: &[],
            untagged_fields: None,
        }
    }

    pub(super) const fn tagged(
        tag: &'static FieldDescriptor,
        fields: &'static [FieldDescriptor],
        variants: &'static [VariantDescriptor],
    ) -> Self {
        Self {
            discriminator: Discriminator::Internal(tag),
            fields,
            variants,
            untagged_fields: None,
        }
    }

    pub(super) const fn external(variants: &'static [VariantDescriptor]) -> Self {
        Self {
            discriminator: Discriminator::External,
            fields: &[],
            variants,
            untagged_fields: None,
        }
    }
}
