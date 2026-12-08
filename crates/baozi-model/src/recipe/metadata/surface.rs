use std::ops::Bound::{Excluded, Included, Unbounded};

use super::RecordKind as R;
use super::slots::*;
use super::{
    DefaultHint, FieldDescriptor, RecordDescriptor, ScalarWidth, SlotDescriptor, ValueDimension,
    VariantDescriptor,
};

const UNIT: SlotDescriptor = F32.number_range(Included(0.0), Included(1.0));
const COLOR: SlotDescriptor = fixed(4, &UNIT);
const POSITIVE_LENGTH: SlotDescriptor = METERS.number_range(Excluded(0.0), Unbounded);
const ANGLE32: SlotDescriptor = numeric(ScalarWidth::F32, ValueDimension::AngleDegrees);

pub(super) static EDGE_WEAR: RecordDescriptor = RecordDescriptor::plain(&[
    req("wear_color", fixed(3, &UNIT)),
    req("wear_roughness", UNIT),
    req("wear_metallic", UNIT),
    req(
        "dihedral_threshold_deg",
        DEGREES.number_range(Included(0.0), Included(180.0)),
    ),
    req("wear_width_m", POSITIVE_LENGTH),
    req("intensity", UNIT),
]);

pub(super) static CAVITY_AO: RecordDescriptor = RecordDescriptor::plain(&[
    req("ao_darkening", UNIT),
    req("ao_roughness_boost", UNIT),
    req(
        "ray_samples",
        U32.number_range(Included(4.0), Included(32.0)),
    ),
    req("max_distance_m", POSITIVE_LENGTH),
]);

pub(super) static ROUGHNESS_NOISE: RecordDescriptor = RecordDescriptor::plain(&[
    req("scale", U32.number_range(Included(1.0), Included(256.0))),
    req("octaves", U32.number_range(Included(1.0), Included(6.0))),
    req(
        "persistence_bp",
        U32.number_range(Included(100.0), Included(900.0)),
    ),
    req("seed", U64),
    req("amplitude", UNIT),
]);

pub(super) static DECAL_PROJECTION: RecordDescriptor = tagged!(
    "kind", &[req("height_m", POSITIVE_LENGTH), req("front_facing_only", BOOL)],
    "planar" => &[
        req("origin", LENGTH3), req("u_axis", VEC3), req("v_axis", VEC3),
        req("width_m", POSITIVE_LENGTH), req("max_depth_m", POSITIVE_LENGTH),
    ],
    "cylindrical" => &[
        req("axis_origin", LENGTH3), req("axis_dir", VEC3), req("zero_angle_dir", VEC3),
        req("angular_span_deg", DEGREES.number_range(Excluded(0.0), Included(360.0))),
        req("min_radius_m", METERS.number_range(Included(0.0), Unbounded)),
        req("max_radius_m", POSITIVE_LENGTH),
    ],
);

const PATTERN_COLOR: FieldDescriptor = req("color", COLOR);
const BACKGROUND: FieldDescriptor = nullable("background", COLOR);
const STROKE: FieldDescriptor = req("stroke_width", F32.number_range(Excluded(0.0), Unbounded));
const OPT_STROKE: FieldDescriptor =
    nullable("stroke_width", F32.number_range(Excluded(0.0), Unbounded));
pub(super) static DECAL_PATTERN: RecordDescriptor = tagged!(
    "kind", &[],
    "text" => &[
        req("text", STRING),
        opt("color", COLOR, DefaultHint::Vector(&[0.0, 0.0, 0.0, 1.0])),
        BACKGROUND,
        opt("stroke_width", STROKE.slot, DefaultHint::Float(0.06)),
    ],
    "caution_stripes" => &[req("color_a", COLOR), req("color_b", COLOR), req("count", U32), req("angle_deg", ANGLE32)],
    "radial_dial" => &[
        req("ticks", U32), req("major_every", U32), PATTERN_COLOR, BACKGROUND,
        req("inner_radius", F32), req("outer_radius", F32),
    ],
    "badge" => &[req("border_color", COLOR), req("fill_color", COLOR), req("text", STRING), req("text_color", COLOR), OPT_STROKE],
    "polyline" => &[req("points", array(&fixed(2, &UNIT))), req("closed", BOOL), PATTERN_COLOR, STROKE],
    "sketch" => &[
        req("profile", rec(R::Profile)), nullable("fill", COLOR),
        nullable("gradient", rec(R::DecalGradient)), nullable("stroke", COLOR), OPT_STROKE, BACKGROUND,
    ],
    "image" => &[req("logical_ref", STRING), TINT],
    "svg" => &[req("logical_ref", STRING), TINT, BACKGROUND],
);

const TINT: FieldDescriptor = opt("tint", COLOR, DefaultHint::Vector(&[1.0; 4]));
const UV: SlotDescriptor = fixed(2, &UNIT);
pub(super) static DECAL_GRADIENT: RecordDescriptor = tagged!(
    "kind", &[req("color_a", COLOR), req("color_b", COLOR)],
    "linear" => &[req("start", UV), req("end", UV)],
    "radial" => &[req("center", UV), req("radius", STROKE.slot)],
);
