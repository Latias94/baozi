use super::DefaultHint::{Bool, EmptyArray, EmptyObject, Float, String};
use super::RecordKind as R;
use super::slots::*;
use super::{
    FieldDescriptor, RecordDescriptor, ScalarWidth, SlotDescriptor, ValueConstraint,
    ValueDimension, VariantDescriptor,
};

const RECIPE_FIELDS: [FieldDescriptor; 10] = [
    req(
        "schema_version",
        U32.literal()
            .with_constraint(ValueConstraint::UnsignedConstant(
                crate::RECIPE_SCHEMA_VERSION as u64,
            )),
    ),
    opt(
        "up_axis",
        tokens(&["pos_y", "pos_z", "y", "z"]).literal(),
        String("pos_y"),
    ),
    nullable("name", STRING),
    opt("materials", map(&rec(R::Material)), EmptyObject),
    opt("defs", map(&rec(R::Node)), EmptyObject),
    opt("roots", array(&rec(R::Placement)), EmptyArray),
    opt("animations", array(&rec(R::Animation)), EmptyArray),
    opt("motions", array(&rec(R::Motion)), EmptyArray),
    opt("skeletons", map(&rec(R::Skeleton)), EmptyObject),
    opt("textures", map(&rec(R::Texture)), EmptyObject),
];

pub(super) static RECIPE: RecordDescriptor = RecordDescriptor::plain(&RECIPE_FIELDS);

const PARAMS: FieldDescriptor = FieldDescriptor {
    required: false,
    ..req("params", map(&rec(R::Parameter)).literal())
};
const TEMPLATE_FIELDS: [FieldDescriptor; RECIPE_FIELDS.len() + 1] = {
    let mut fields = [PARAMS; RECIPE_FIELDS.len() + 1];
    let (recipe, _) = fields.split_at_mut(RECIPE_FIELDS.len());
    recipe.copy_from_slice(&RECIPE_FIELDS);
    fields
};

pub(super) static RECIPE_TEMPLATE: RecordDescriptor = RecordDescriptor::plain(&TEMPLATE_FIELDS);

const INT_TYPE: &str = "int";
const UINT_TYPE: &str = "uint";
const FLOAT_TYPE: &str = "float";
const BOOL_TYPE: &str = "bool";
const STRING_TYPE: &str = "string";
const FLOAT_OVERRIDE: SlotDescriptor = numeric(ScalarWidth::F64, ValueDimension::Other).literal();

const fn parameter_fields(slot: SlotDescriptor, bound: SlotDescriptor) -> [FieldDescriptor; 3] {
    [
        req("default", slot.literal()),
        nullable("min", bound.literal()),
        nullable("max", bound.literal()),
    ]
}

pub(super) static PARAMETER: RecordDescriptor = tagged!(
    "type", &[nullable("description", STRING.literal())],
    FLOAT_TYPE => &parameter_fields(F64, F64),
    INT_TYPE => &parameter_fields(I64, I64),
    UINT_TYPE => &parameter_fields(U64, U64),
    BOOL_TYPE => &parameter_fields(BOOL, NULL),
    STRING_TYPE => &parameter_fields(STRING, NULL),
);

pub(super) static TYPED_PARAM_VALUE: RecordDescriptor = tagged!(
    "kind", &[],
    INT_TYPE => &[req("value", I64.literal())],
    UINT_TYPE => &[req("value", U64.literal())],
    FLOAT_TYPE => &[req("value", FLOAT_OVERRIDE)],
    BOOL_TYPE => &[req("value", BOOL.literal())],
    STRING_TYPE => &[req("value", STRING.literal())],
);

static PARAMETER_OVERRIDE: SlotDescriptor = any_of(&[
    I64.literal(),
    U64.literal(),
    FLOAT_OVERRIDE,
    BOOL.literal(),
    STRING.literal(),
    rec(R::TypedParamValue),
]);

/// Wire shapes accepted for a session edit's explicit parameter override.
pub const fn parameter_override() -> &'static SlotDescriptor {
    &PARAMETER_OVERRIDE
}

pub(super) static COMPILE_PROFILE: RecordDescriptor = RecordDescriptor::plain(&[
    opt("default_engine", ENGINE.literal(), String("auto")),
    opt("validate_f32_export_precision", BOOL.literal(), Bool(false)),
    opt("smooth_angle_deg", DEGREES.literal(), Float(45.0)),
    opt("check_coarse_overlap", BOOL.literal(), Bool(false)),
    opt("embed_mating_metadata", BOOL.literal(), Bool(false)),
    opt(
        "normal_weighting",
        tokens(&["triangle_area", "face_weighted"]).literal(),
        String("triangle_area"),
    ),
]);

const ROOT_INDEX: VariantDescriptor = external!("index", USIZE.literal());
const ROOT_NAME: VariantDescriptor = external!("name", STRING.literal());
pub(super) static EXISTING_ROOT_TARGET: RecordDescriptor =
    RecordDescriptor::external(&[ROOT_INDEX, ROOT_NAME]);
pub(super) static ROOT_TARGET: RecordDescriptor =
    RecordDescriptor::external(&[ROOT_INDEX, ROOT_NAME, VariantDescriptor::new("append", &[])]);
