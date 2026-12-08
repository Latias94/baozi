use std::ops::Bound::{Excluded, Included, Unbounded};

use crate::recipe::conditioning::{
    default_decomposition_max_concavity, default_decomposition_max_hulls,
    default_decomposition_resolution,
};

use super::DefaultHint::{Bool, EmptyArray, Float, Unsigned, Vector};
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

const ANGULAR_QPOS0: super::FieldDescriptor = nullable(
    "qpos0",
    DEGREES.with_description("Joint coordinate at the authored rest pose"),
);

pub(super) static KINEMATIC_JOINT: RecordDescriptor = tagged!(
    "kind", &[
        req("name", STRING),
        opt("axis", VEC3, Vector(&[0.0, 0.0, 1.0])),
        nullable("damping", NONNEGATIVE.with_description("Damping in Nms/rad for angular joints or Ns/m for prismatic joints")),
        nullable("friction", NONNEGATIVE),
        nullable("stiffness", NONNEGATIVE),
        nullable("armature", NONNEGATIVE.with_description("Reflected inertia in kg·m² for angular joints or mass in kg for prismatic joints")),
        nullable("actuator", rec(R::JointActuator)),
    ],
    "fixed" => &[nullable("limits", NULL), nullable("mimic", NULL), nullable("qpos0", NULL)],
    "revolute" => &[nullable("limits", rec(R::RevoluteLimits)), nullable("mimic", rec(R::RevoluteMimic)), ANGULAR_QPOS0],
    "continuous" => &[nullable("limits", NULL), nullable("mimic", rec(R::RevoluteMimic)), ANGULAR_QPOS0],
    "prismatic" => &[
        nullable("limits", rec(R::PrismaticLimits)),
        nullable("mimic", rec(R::PrismaticMimic)),
        nullable("qpos0", METERS.with_description("Joint coordinate at the authored rest pose")),
    ],
);

pub(super) static JOINT_ACTUATOR: RecordDescriptor = RecordDescriptor::plain(&[
    req(
        "mode",
        tokens(&["passive", "position", "velocity", "torque"]),
    ),
    nullable(
        "kp",
        NONNEGATIVE.with_description(
            "Joint-output proportional gain in Nm/rad for angular joints or N/m for prismatic joints",
        ),
    ),
    nullable(
        "kd",
        NONNEGATIVE.with_description(
            "Joint-output damping gain in Nms/rad for angular joints or Ns/m for prismatic joints",
        ),
    ),
    nullable(
        "gear",
        F64.with_description("Finite, nonzero signed ratio of actuator motion to joint motion"),
    ),
    nullable(
        "effort",
        NONNEGATIVE.with_description(
            "Joint-output effort limit in Nm for angular joints or N for prismatic joints",
        ),
    ),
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
    opt(
        "max_hulls",
        U32.number_range(Included(1.0), Included(32.0)),
        Unsigned(default_decomposition_max_hulls() as u64),
    ),
    opt(
        "max_concavity",
        POSITIVE,
        Float(default_decomposition_max_concavity()),
    ),
    opt(
        "resolution",
        U32.number_range(Included(4.0), Included(32.0)),
        Unsigned(default_decomposition_resolution() as u64),
    ),
]);
