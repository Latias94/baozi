use std::ops::Bound::{Excluded, Included, Unbounded};

use super::BareNameRule::TextLiteral;
use super::DefaultHint::{Bool, EmptyArray, EmptyObject, Float, String, Unsigned, Vector};
use super::RecordKind as R;
use super::ValueDimension::{AreaSquareMeters, Other};
use super::slots::*;
use super::{
    FieldDescriptor, RecordDescriptor, ScalarWidth, SlotDescriptor, ValueConstraint,
    VariantDescriptor,
};

pub(super) static PLACEMENT: RecordDescriptor = RecordDescriptor::plain(&[
    nullable("source", DEF_REF),
    nullable("name", STRING),
    opt("transform", rec(R::Transform), EmptyObject),
    opt("ground", BOOL, Bool(false)),
    nullable("material", MATERIAL_REF),
    opt("children", array(&rec(R::Placement)), EmptyArray),
    nullable("attach", rec(R::Attach)),
    nullable("skin", rec(R::Skin)),
    opt(
        "morph_weights",
        map(&F64)
            .with_description("Morph weights keyed by name, mesh/morph, or #mesh_ordinal/morph"),
        EmptyObject,
    ),
    nullable("rigid_body", rec(R::RigidBody)),
    nullable("joint", rec(R::KinematicJoint)),
    nullable("collision", DEF_REF),
    opt(
        "site",
        BOOL.with_description("Named massless reference frame without a source or link physics"),
        Bool(false),
    ),
]);

pub(super) static TRANSFORM: RecordDescriptor = RecordDescriptor::plain(&[
    opt("translate", LENGTH3, Vector(&[0.0; 3])),
    opt("rotate_deg", fixed(3, &DEGREES), Vector(&[0.0; 3])),
    opt("scale", VEC3, Vector(&[1.0; 3])),
]);

const ALIGN_ANCHOR: SlotDescriptor = tokens(&["min", "center", "max"]);
pub(super) static AXIS_ALIGN: RecordDescriptor = RecordDescriptor::plain(&[
    req("source", ALIGN_ANCHOR),
    req("target", ALIGN_ANCHOR),
    opt("offset", METERS, Float(0.0)),
]);

pub(super) static PROFILE: RecordDescriptor = RecordDescriptor::plain(&[
    req("outer", LENGTH_PAIRS),
    opt("holes", array(&LENGTH_PAIRS), EmptyArray),
]);

const FEATURE_LENGTH: SlotDescriptor = METERS.number_range(Excluded(0.0), Unbounded);
const FEATURE_MARGIN: SlotDescriptor = METERS.number_range(Included(0.0), Unbounded);
pub(super) static FACE_FEATURE_OP: RecordDescriptor = tagged!(
    "kind", &[
        req("profile", rec(R::Profile)),
        opt("offset", LENGTH2, Vector(&[0.0; 2])),
    ],
    "cut_extrude" => &[
        req("depth", FEATURE_LENGTH),
        nullable("through_margin", FEATURE_MARGIN.with_description("Extension above the plane. Defaults to 0.0001 m")),
    ],
    "boss_extrude" => &[
        req("height", FEATURE_LENGTH),
        nullable("top_chamfer", FEATURE_LENGTH),
        nullable("embed_margin", FEATURE_MARGIN.with_description("Extension below the plane. Defaults to 0.0001 m")),
    ],
);

const CURVE_KINDS: &[&str] = &["arc", "cubic_bezier", "catmull_rom", "polyline_3d"];
const PATH_KIND: FieldDescriptor = FieldDescriptor {
    required: false,
    ..req("kind", tokens(CURVE_KINDS).literal())
};
const PATH_CLOSED: FieldDescriptor = opt("closed", BOOL, Bool(false));
pub(super) static PATH: RecordDescriptor = RecordDescriptor {
    discriminator: super::Discriminator::Internal(&PATH_KIND),
    fields: &[
        nullable("up_hint", VEC3),
        opt("twist_deg", DEGREES, Float(0.0)),
    ],
    variants: &[
        VariantDescriptor::new(
            CURVE_KINDS[0],
            &[
                req("center", LENGTH3),
                req("radius", METERS.number_range(Excluded(0.0), Unbounded)),
                req("normal", VEC3),
                req("start_dir", VEC3),
                req("angle_deg", DEGREES),
                req("segments", U32),
            ],
        ),
        VariantDescriptor::new(
            CURVE_KINDS[1],
            &[
                req("p0", LENGTH3),
                req("p1", LENGTH3),
                req("p2", LENGTH3),
                req("p3", LENGTH3),
                req("segments", U32),
            ],
        ),
        VariantDescriptor::new(
            CURVE_KINDS[2],
            &[
                req("control_points", array(&LENGTH3)),
                PATH_CLOSED,
                req("segments_per_span", U32),
            ],
        ),
        VariantDescriptor::new(
            CURVE_KINDS[3],
            &[
                req("points", array(&LENGTH3)),
                req("bend_radius_m", FEATURE_MARGIN),
                opt(
                    "segments_per_bend",
                    U32.number_range(Included(1.0), Unbounded),
                    Unsigned(8),
                ),
                PATH_CLOSED,
            ],
        ),
    ],
    untagged_fields: Some(&[req("points", array(&LENGTH3)), PATH_CLOSED]),
};

pub(super) static LOFT_SECTION: RecordDescriptor = RecordDescriptor::plain(&[
    req("profile", rec(R::Profile)),
    opt("transform", rec(R::Transform), EmptyObject),
    nullable("seam_index", USIZE),
]);

pub(super) static SKELETON_HULL_NODE: RecordDescriptor = RecordDescriptor::plain(&[
    req(
        "id",
        STRING.with_description("Nonempty and unique within this hull"),
    ),
    nullable(
        "parent",
        STRING.with_description("Local joint ID. Omitted at the single root"),
    ),
    req("position", LENGTH3),
    req(
        "radius",
        fixed(2, &FEATURE_LENGTH).with_description("Elliptical semi-axes [rx, ry]"),
    ),
    opt("roll_deg", DEGREES, Float(0.0)),
]);

const DEFORM_AXIS: FieldDescriptor = req("axis", AXIS.literal());
const BEND_FIELDS: &[FieldDescriptor] =
    &[req("bend_axis", AXIS.literal()), req("angle_deg", DEGREES)];
pub(super) const DEFORM_BZI_SYNTAX: &str = "In .bzi 1, `kind: bend` accepts `anchor: start | center`. Start is the default. Center fixes the midpoint cross-section and lowers to `kind: bend_centered`, whose anchor can be omitted or set to `center`.";

pub(super) static DEFORM: RecordDescriptor = tagged!(
    "kind", &[DEFORM_AXIS],
    "bend" => BEND_FIELDS,
    "twist" => &[req("angle_deg", DEGREES)],
    "taper" => &[req("scale_start", fixed(2, &F64)), req("scale_end", fixed(2, &F64))],
    "bend_centered" => BEND_FIELDS,
);

pub(super) static BZI_DEFORM: RecordDescriptor = RecordDescriptor {
    fields: &[
        DEFORM_AXIS,
        FieldDescriptor {
            required: false,
            ..req("anchor", tokens(&["start", "center"]).literal())
        },
    ],
    ..DEFORM
};

pub(super) static NORMAL_TRANSFER_MODE: RecordDescriptor = tagged!(
    "kind", &[],
    "sphere" => &[req("center", LENGTH3), nullable("radii", fixed(3, &FEATURE_LENGTH).with_description("Positive ellipsoid radii in meters. Omission uses a unit sphere"))],
    "from_surface" => &[req("proxy", DEF_REF.with_description("Nearest-triangle shading normals in the shared frame. Ties use the lowest face ID"))],
);

const SELECTOR_SHAPE_NAME: SlotDescriptor = SlotDescriptor {
    resolve_part_shape_name: true,
    ..STRING
};
const FACE: SlotDescriptor = rec(R::FaceSelector);
pub(super) static FACE_SELECTOR: RecordDescriptor = RecordDescriptor::external(&[
    VariantDescriptor::new("all", &[]),
    VariantDescriptor::new("unpainted", &[]),
    external!("facing", rec(R::SelectorFacing)),
    external!("in_box", rec(R::SelectorBox)),
    external!("tag", STRING),
    external!("material", U32),
    external!("area_gt", numeric(ScalarWidth::F64, AreaSquareMeters)),
    external!("and", array(&FACE)),
    external!("or", array(&FACE)),
    external!("not", FACE),
    VariantDescriptor::new("top", &[]),
    VariantDescriptor::new("bottom", &[]),
    VariantDescriptor::new("sides", &[]),
    external!("from_part", SELECTOR_SHAPE_NAME),
]);

const EDGE: SlotDescriptor = rec(R::EdgeSelector);
pub(super) static EDGE_SELECTOR: RecordDescriptor = RecordDescriptor::external(&[
    VariantDescriptor::new("all", &[]),
    VariantDescriptor::new("convex", &[]),
    VariantDescriptor::new("concave", &[]),
    external!("dihedral_angle_gt", DEGREES),
    external!("face_tag", rec(R::SelectorFaceTag)),
    external!("and", array(&EDGE)),
    external!("or", array(&EDGE)),
    external!("not", EDGE),
    VariantDescriptor::new("boolean_seam", &[]),
    external!("on_seam", rec(R::SelectorOnSeam)),
    VariantDescriptor::new("sharp", &[]),
    VariantDescriptor::new("vertical", &[]),
    VariantDescriptor::new("horizontal", &[]),
    VariantDescriptor::new("top_rim", &[]),
    VariantDescriptor::new("bottom_rim", &[]),
]);

pub(super) static SELECTOR_BOX: RecordDescriptor =
    RecordDescriptor::plain(&[req("min", LENGTH3), req("max", LENGTH3)]);

pub(super) static SELECTOR_FACING: RecordDescriptor =
    RecordDescriptor::plain(&[req("dir", VEC3), req("angle_tol_deg", DEGREES)]);

pub(super) static SELECTOR_FACE_TAG: RecordDescriptor = RecordDescriptor::plain(&[
    req("tag", STRING),
    req("match_mode", tokens(&["any", "both"])),
]);

pub(super) static SELECTOR_ON_SEAM: RecordDescriptor =
    RecordDescriptor::plain(&[req("a", SELECTOR_SHAPE_NAME), req("b", SELECTOR_SHAPE_NAME)]);

pub(super) static CREASE: RecordDescriptor = RecordDescriptor::plain(&[
    req("selector", EDGE),
    req("weight", F64),
    opt("assertion", rec(R::Assertion), String("none")),
]);

pub(super) static ASSERTION: RecordDescriptor = RecordDescriptor::external(&[
    VariantDescriptor::new("none", &[]),
    VariantDescriptor::new("non_empty", &[]),
    external!("exact_count", USIZE),
]);

pub(super) static SOCKET_DEF: RecordDescriptor = RecordDescriptor::plain(&[
    req("name", STRING),
    req("origin", LENGTH3),
    req("up", VEC3),
    req("forward", VEC3),
]);

pub(super) static SOCKET_REF: RecordDescriptor = RecordDescriptor::external(&[
    external!("named", STRING),
    external!(
        "anchor",
        tokens(&[
            "center",
            "bottom_center",
            "top_center",
            "min_x",
            "max_x",
            "min_y",
            "max_y",
            "min_z",
            "max_z"
        ])
        .with_bare_name(TextLiteral)
    ),
]);

const GAP: FieldDescriptor = opt("gap", METERS, Float(0.0));
pub(super) static ATTACH: RecordDescriptor = tagged!(
    "kind", &[GAP],
    "on_top" => &[],
    "socket" => &[
        req("parent_socket", rec(R::SocketRef)),
        req("child_socket", rec(R::SocketRef)),
        opt("twist_deg", DEGREES, Float(0.0)),
    ],
);

// The wire value is f64. A nonzero value must narrow to a finite, nonzero f32.
const MAX_ERROR: SlotDescriptor = numeric(ScalarWidth::F64, Other)
    .with_description("Maximum error in source mesh-local units")
    .with_constraint(ValueConstraint::Number {
        min: Excluded(f32::from_bits(1) as f64 / 2.0),
        max: Included(f32::MAX as f64),
        allow_zero: true,
    });

pub(super) static CLEANUP: RecordDescriptor = tagged!(
    "step", &[],
    "remove_degenerates" => &[],
    "weld_vertices" => &[],
    "fix_infacing_normals" => &[],
    "simplify" => &[
        nullable("target_ratio", F64.number_range(Excluded(0.0), Included(1.0))).exactly_one("simplify_target"),
        nullable("target_triangles", U32.number_range(Included(1.0), Unbounded)).exactly_one("simplify_target"),
        nullable("max_error", MAX_ERROR),
        opt("lock_boundaries", BOOL, Bool(true)),
        opt("lock_seams", BOOL, Bool(true)),
    ],
    "recompute_normals" => &[
        nullable("smooth_angle_deg", DEGREES.number_range(Included(0.0), Included(180.0))),
        opt("overwrite_existing", BOOL, Bool(false)),
        opt("recompute_tangents", BOOL, Bool(false)),
    ],
);
