use super::DefaultHint::{Float, String, Unsigned};
use super::RecordKind as R;
use super::ValueDimension::{AngleDegrees, LengthMeters, Other, Seconds, Unitless};
use super::slots::*;
use super::{
    DimensionDispatch, FieldDescriptor, RecordDescriptor, ScalarWidth, SlotDescriptor,
    VariantDescriptor,
};

const TIME: SlotDescriptor = numeric(ScalarWidth::F64, Seconds);
const CLIP: FieldDescriptor = nullable("clip", STRING);
const TARGET: FieldDescriptor = req("target", STRING);

pub(super) static ANIMATION: RecordDescriptor = RecordDescriptor::plain(&[
    CLIP,
    TARGET,
    req("timestamps", array(&TIME)),
    opt(
        "interpolation",
        tokens(&["linear", "step", "slerp"]),
        String("linear"),
    ),
    req("values", rec(R::TrackValues)),
]);

pub(super) static TRACK_VALUES: RecordDescriptor = RecordDescriptor::external(&[
    external!(
        "translation",
        array(&fixed(3, &numeric(ScalarWidth::F32, LengthMeters)))
    ),
    external!("rotation", array(&fixed(4, &F32))),
    external!("scale", array(&fixed(3, &F32))),
    external!("axis_angle_deg", rec(R::AxisAngle)),
    external!("euler_deg", rec(R::Euler)),
    external!("morph_weight", rec(R::MorphWeight)),
]);

pub(super) static AXIS_ANGLE: RecordDescriptor =
    RecordDescriptor::plain(&[req("axis", VEC3), req("angles_deg", array(&DEGREES))]);

pub(super) static EULER: RecordDescriptor = RecordDescriptor::plain(&[
    req("order", tokens(&["xyz", "xzy", "yxz", "yzx", "zxy", "zyx"])),
    req("values", array(&fixed(3, &DEGREES))),
]);

pub(super) static MORPH_WEIGHT: RecordDescriptor = RecordDescriptor::plain(&[
    req(
        "channel",
        STRING.with_description("Morph target name, optionally qualified by mesh name or ordinal"),
    ),
    req("values", array(&F32)),
]);

const CHANNEL_FIELD: FieldDescriptor = req("channel", rec(R::Channel));
const CHANNEL_TAG: &str = "kind";
const ROTATE: &str = "rotate";
const TRANSLATE: &str = "translate";
const SCALE: &str = "scale";
const AXIS_FIELD: FieldDescriptor = req("axis", VEC3);
const AMPLITUDE: FieldDescriptor = req("amplitude", numeric(ScalarWidth::F64, Other))
    .with_dispatch(DimensionDispatch {
        sibling_path: &[CHANNEL_FIELD.name, CHANNEL_TAG],
        cases: &[
            (ROTATE, AngleDegrees),
            (TRANSLATE, LengthMeters),
            (SCALE, Unitless),
        ],
    });

pub(super) static MOTION: RecordDescriptor = tagged!(
    "kind", &[
        CLIP,
        TARGET,
        req("start_time", TIME),
        req("duration", TIME),
        opt("extrapolation", tokens(&["clamp", "repeat", "ping_pong"]), String("clamp")),
    ],
    "spin" => &[
        AXIS_FIELD,
        req("start_angle_deg", DEGREES),
        req("angle_deg", DEGREES),
        opt("max_step_deg", DEGREES, Float(45.0)),
    ],
    "oscillate" => &[
        CHANNEL_FIELD,
        AMPLITUDE,
        req("cycles", F64),
        req("phase_deg", DEGREES),
        opt("samples_per_cycle", USIZE, Unsigned(16)),
    ],
    "orbit" => &[
        req("center", LENGTH3),
        AXIS_FIELD,
        req("angle_deg", DEGREES),
        req("orient_to_tangent", BOOL),
        opt("samples", USIZE, Unsigned(24)),
    ],
);

pub(super) static CHANNEL: RecordDescriptor = tagged!(
    CHANNEL_TAG, &[AXIS_FIELD],
    ROTATE => &[],
    TRANSLATE => &[],
    SCALE => &[],
);
