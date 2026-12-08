use std::ops::Bound::{Excluded, Included, Unbounded};

use crate::recipe::NodeDef;

use super::DefaultHint::{Bool, EmptyArray, Float, String, Unsigned};
use super::RecordKind as R;
use super::slots::*;
use super::{RecordDescriptor, SlotDescriptor, ValueConstraint, VariantDescriptor};

const SOURCE: super::FieldDescriptor = req("source", DEF_REF);
const SEGMENTS: super::FieldDescriptor = req("segments", U32);
const ASSERTION: super::FieldDescriptor = opt("assertion", rec(R::Assertion), String("none"));
const FACE_SELECTION: super::FieldDescriptor = req("selector", rec(R::FaceSelector));
const POSITIVE_METERS: SlotDescriptor = METERS.number_range(Excluded(0.0), Unbounded);
const INHERITED_GUTTER_PX: super::FieldDescriptor = nullable("gutter_px", U32);
const BAKE_RESOLUTION: super::FieldDescriptor = opt(
    "resolution",
    U32.number_range(
        Included(64.0),
        Included(crate::recipe::surface::MAX_BAKE_RESOLUTION as f64),
    ),
    Unsigned(256),
);

macro_rules! nodes {
    ($($kind:ident, $name:literal => $fields:expr),+ $(,)?) => {
        pub(super) static NODE: RecordDescriptor = tagged!("op", &[], $($name => $fields),+);

        /// Returns the canonical operation descriptor for a typed definition.
        pub fn node_op_for_def(def: &NodeDef) -> &'static VariantDescriptor {
            enum Index { $($kind),+ }
            let index = match def {
                $(NodeDef::$kind { .. } => Index::$kind),+
            };
            &NODE.variants[index as usize]
        }
    };
}

nodes! {
    Box, "box" => &[req("size", LENGTH3)],
    ChamferedBox, "chamfered_box" => &[req("size", LENGTH3), req("chamfer", METERS)],
    Cylinder, "cylinder" => &[
        req("radius_bottom", METERS),
        req("radius_top", METERS),
        req("height", METERS),
        SEGMENTS,
    ],
    Cone, "cone" => &[req("radius", METERS), req("height", METERS), SEGMENTS],
    Sphere, "sphere" => &[req("radius", METERS), req("segments_u", U32), req("segments_v", U32)],
    Capsule, "capsule" => &[
        req("radius", METERS),
        req("cylinder_height", METERS),
        req("segments_u", U32),
        req("segments_v", U32),
    ],
    Torus, "torus" => &[
        req("major_radius", METERS),
        req("minor_radius", METERS),
        req("major_segments", U32),
        req("minor_segments", U32),
    ],
    Extrude, "extrude" => &[
        req("profile", rec(R::Profile)),
        req("height", METERS),
        nullable("top_chamfer", METERS).at_most_one("top_edge"),
        nullable("bottom_chamfer", METERS).at_most_one("bottom_edge"),
        nullable("top_fillet_m", POSITIVE_METERS).at_most_one("top_edge"),
        nullable("bottom_fillet_m", POSITIVE_METERS).at_most_one("bottom_edge"),
        nullable("fillet_segments", U32.number_range(Included(2.0), Included(32.0)).with_description("Defaults to 4")),
    ],
    Revolve, "revolve" => &[req("points_rz", LENGTH_PAIRS), SEGMENTS],
    Sweep, "sweep" => &[
        req("profile", rec(R::Profile)),
        req("path", rec(R::Path)),
        nullable("scale_end", F64).at_most_one("sweep_scale"),
        nullable("profile_scale_curve", array(&fixed(2, &F64))).at_most_one("sweep_scale"),
    ],
    Loft, "loft" => &[
        req("sections", array(&rec(R::LoftSection))),
        opt("closed", BOOL, Bool(false)),
        nullable("resample_segments", U32),
    ],
    Shell, "shell" => &[
        SOURCE,
        req("thickness", METERS),
        opt("direction", tokens(&["inward", "outward", "centered"]).literal(), String("inward")),
        nullable("open_faces", rec(R::FaceSelector)),
        ASSERTION,
    ],
    Deform, "deform" => &[SOURCE, req("deform", rec(R::Deform)), nullable("segments", U32)],
    BevelEdges, "bevel_edges" => &[
        SOURCE,
        req("selector", rec(R::EdgeSelector)),
        req("width", METERS),
        opt("segments", U32, Unsigned(1)),
        ASSERTION,
    ],
    Subdivide, "subdivide" => &[
        SOURCE,
        req("levels", U32),
        opt("scheme", tokens(&["catmull_clark", "loop"]), String("catmull_clark")),
        opt("creases", array(&rec(R::Crease)), EmptyArray),
        opt("smooth_normals", BOOL, Bool(true)),
    ],
    Transform, "transform" => &[SOURCE, req("transform", rec(R::Transform))],
    Mirror, "mirror" => &[SOURCE, req("axis", AXIS)],
    PaintMaterial, "paint_material" => &[
        SOURCE,
        FACE_SELECTION,
        req("material", MATERIAL_REF),
        ASSERTION,
    ],
    TagFaces, "tag_faces" => &[
        SOURCE,
        FACE_SELECTION,
        req("tag", STRING),
        ASSERTION,
    ],
    AsOrigin, "as_origin" => &[SOURCE, req("origin", STRING)],
    ArrayLinear, "array_linear" => &[SOURCE, req("count", USIZE), req("step", LENGTH3)],
    ArrayRadial, "array_radial" => &[
        SOURCE,
        req("count", USIZE),
        req("axis", VEC3),
        req("angle_deg", DEGREES),
    ],
    DefineSockets, "define_sockets" => &[SOURCE, req("sockets", array(&rec(R::SocketDef)))],
    Boolean, "boolean" => &[
        req("operation", tokens(&["union", "difference", "intersection"])),
        req("left", DEF_REF),
        req("right", DEF_REF),
        nullable("engine", ENGINE),
    ],
    Group, "group" => &[req("children", array(&rec(R::Placement)))],
    PlaceOnTop, "place_on_top" => &[
        req("target", DEF_REF),
        req("child", DEF_REF),
        opt("gap", METERS, Float(0.0)),
        nullable("target_name", STRING),
        nullable("child_name", STRING),
    ],
    AttachSocket, "attach_socket" => &[
        req("target", DEF_REF),
        req("child", DEF_REF),
        req("target_socket", rec(R::SocketRef)),
        req("child_socket", rec(R::SocketRef)),
        nullable("target_name", STRING),
        nullable("child_name", STRING),
    ],
    ExternalPart, "external_part" => &[req("logical_ref", STRING)],
    ExternalSolid, "external_solid" => &[
        req("logical_ref", STRING),
        nullable("node_filter", STRING),
        nullable("material", MATERIAL_REF),
    ],
    ConditionExternal, "condition_external" => &[
        SOURCE,
        req("steps", array(&rec(R::Cleanup)).with_constraint(ValueConstraint::ArrayLength { min: 1, max: 32 })),
    ],
    FitBounds, "fit_bounds" => &[
        SOURCE,
        nullable("target_extent_m", POSITIVE_METERS).exactly_one("fit_target"),
        nullable("fit_box_m", fixed(3, &POSITIVE_METERS)).exactly_one("fit_target"),
        opt("center_xz", BOOL, Bool(true)),
        opt("ground_y", BOOL, Bool(true)),
    ],
    CollisionProxy, "collision_proxy" => &[
        SOURCE,
        opt("kind", rec(R::CollisionProxyKind), String("box")),
        opt("margin_m", METERS.number_range(Included(0.0), Unbounded), Float(0.0)),
        opt("segments", U32.number_range(Included(8.0), Included(64.0)), Unsigned(16)),
    ],
    InsetFaces, "inset_faces" => &[
        SOURCE,
        FACE_SELECTION,
        req("distance", METERS),
        opt("depth", METERS, Float(0.0)),
        opt("individual", BOOL, Bool(false)),
        ASSERTION,
    ],
    ExtrudeFaces, "extrude_faces" => &[
        SOURCE,
        FACE_SELECTION,
        req("distance", METERS),
        opt("scale", F64, Float(1.0)),
        opt("individual", BOOL, Bool(false)),
        ASSERTION,
    ],
    FaceFeature, "face_feature" => &[
        SOURCE,
        FACE_SELECTION,
        nullable("up", VEC3.with_description("Local +Y hint. Defaults to global +Y, or -Z near a parallel normal")),
        opt("origin", tokens(&["center", "bounds_min"]), String("center")),
        req("operation", rec(R::FaceFeatureOp)),
        ASSERTION,
        nullable("tag", STRING),
    ],
    Align, "align" => &[
        SOURCE,
        req("target", DEF_REF),
        nullable("x", rec(R::AxisAlign)).at_least_one("align_axes"),
        nullable("y", rec(R::AxisAlign)).at_least_one("align_axes"),
        nullable("z", rec(R::AxisAlign)).at_least_one("align_axes"),
    ],
    AutoUv, "auto_uv" => &[
        SOURCE,
        opt("angle_threshold_deg", DEGREES.number_range(Included(0.0), Included(180.0)), Float(45.0)),
        opt("resolution", U32, Unsigned(1024)),
        opt("gutter_px", U32, Unsigned(4)),
    ],
    BakeSurfaceMaps, "bake_surface_maps" => &[
        SOURCE,
        BAKE_RESOLUTION,
        INHERITED_GUTTER_PX,
        nullable("edge_wear", rec(R::EdgeWear)),
        nullable("cavity_ao", rec(R::CavityAo)),
        nullable("micro_roughness_noise", rec(R::RoughnessNoise)),
    ],
    ProjectDecal, "project_decal" => &[
        SOURCE,
        BAKE_RESOLUTION,
        INHERITED_GUTTER_PX,
        opt("mode", tokens(&["atlas", "mesh_card"]), String("atlas")),
        nullable("lift_m", METERS.number_range(Excluded(0.0), Included(0.01))),
        req("face_selector", rec(R::FaceSelector)),
        req("projection", rec(R::DecalProjection)),
        req("pattern", rec(R::DecalPattern)),
    ],
}
