use std::ops::Bound::{Excluded, Included, Unbounded};

use super::DefaultHint::{Bool, EmptyArray, Float, Vector};
use super::RecordKind as R;
use super::slots::*;
use super::{RecordDescriptor, SlotDescriptor, VariantDescriptor};

pub(super) const POSITIVE: SlotDescriptor = F64.number_range(Excluded(0.0), Unbounded);
pub(super) const NONNEGATIVE: SlotDescriptor = F64.number_range(Included(0.0), Unbounded);
pub(super) const RESTITUTION: SlotDescriptor = F64.number_range(Included(0.0), Included(1.0));

pub(super) static RIGID_BODY: RecordDescriptor = RecordDescriptor::plain(&[
    req("kind", tokens(&["dynamic", "kinematic", "static"])),
    nullable("mass_kg", POSITIVE),
    nullable("density_kg_m3", POSITIVE),
    opt("virtual_inertia", BOOL, Bool(false)),
    opt("disable_collision_with", array(&STRING), EmptyArray),
]);

pub(super) static KINEMATIC_JOINT: RecordDescriptor = tagged!(
    "kind", &[
        req("name", STRING),
        opt("axis", VEC3, Vector(&[0.0, 0.0, 1.0])),
        nullable("damping", NONNEGATIVE),
        nullable("friction", NONNEGATIVE),
        nullable("stiffness", NONNEGATIVE),
        nullable("armature", NONNEGATIVE),
        nullable("actuator", rec(R::JointActuator)),
    ],
    "fixed" => &[nullable("limits", NULL), nullable("mimic", NULL)],
    "revolute" => &[nullable("limits", rec(R::RevoluteLimits)), nullable("mimic", rec(R::RevoluteMimic))],
    "continuous" => &[nullable("limits", NULL), nullable("mimic", rec(R::RevoluteMimic))],
    "prismatic" => &[nullable("limits", rec(R::PrismaticLimits)), nullable("mimic", rec(R::PrismaticMimic))],
);

pub(super) static JOINT_ACTUATOR: RecordDescriptor = RecordDescriptor::plain(&[
    req(
        "mode",
        tokens(&["passive", "position", "velocity", "torque"]),
    ),
    nullable("kp", NONNEGATIVE),
    nullable("kd", NONNEGATIVE),
    nullable("gear", F64),
    nullable("effort", NONNEGATIVE),
]);

const MIMIC_JOINT: super::FieldDescriptor = req("joint", STRING);
const MIMIC_MULTIPLIER: super::FieldDescriptor = opt("multiplier", F64, Float(1.0));

pub(super) static REVOLUTE_MIMIC: RecordDescriptor = RecordDescriptor::plain(&[
    MIMIC_JOINT,
    MIMIC_MULTIPLIER,
    opt("offset_deg", DEGREES, Float(0.0)).at_most_one("offset"),
    opt("offset", DEGREES, Float(0.0)).at_most_one("offset"),
]);

pub(super) static PRISMATIC_MIMIC: RecordDescriptor = RecordDescriptor::plain(&[
    MIMIC_JOINT,
    MIMIC_MULTIPLIER,
    opt("offset_m", METERS, Float(0.0)).at_most_one("offset"),
    opt("offset", METERS, Float(0.0)).at_most_one("offset"),
]);

pub(super) static REVOLUTE_LIMITS: RecordDescriptor = RecordDescriptor::plain(&[
    req("lower_deg", DEGREES),
    req("upper_deg", DEGREES),
    nullable("effort", NONNEGATIVE),
    nullable("velocity", NONNEGATIVE),
]);

pub(super) static PRISMATIC_LIMITS: RecordDescriptor = RecordDescriptor::plain(&[
    req("lower_m", METERS),
    req("upper_m", METERS),
    nullable("effort", NONNEGATIVE),
    nullable("velocity", NONNEGATIVE),
]);

pub(super) static COLLISION_PROXY_KIND: RecordDescriptor = RecordDescriptor::external(&[
    VariantDescriptor::new("box", &[]),
    VariantDescriptor::new("capsule", &[]),
    external!("convex_hull", rec(R::ConvexHull)),
    external!("convex_decomposition", rec(R::ConvexDecomposition)),
]);

pub(super) static CONVEX_HULL: RecordDescriptor = RecordDescriptor::plain(&[nullable(
    "max_vertices",
    U32.number_range(Included(4.0), Unbounded),
)]);

pub(super) static CONVEX_DECOMPOSITION: RecordDescriptor = RecordDescriptor::plain(&[
    req("max_hulls", U32.number_range(Included(1.0), Included(32.0))),
    req("max_concavity", POSITIVE),
    req(
        "resolution",
        U32.number_range(Included(4.0), Included(32.0)),
    ),
]);
