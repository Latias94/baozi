use serde_json::{Value, json};

use crate::registry::{Dimension, Field, Operation};

use super::schema::*;

pub(in crate::registry) const ENGINES: &[&str] = &["auto", "exact", "robust"];
const AXES: &[&str] = &["x", "y", "z"];

pub(super) fn definitions() -> Definitions {
    [
        ("transform", transform()),
        ("profile", profile()),
        ("path", path()),
        ("loft_section", loft_section()),
        ("face_selector", face_selector()),
        ("edge_selector", edge_selector()),
        ("assertion", assertion()),
        ("deform", deform()),
        ("crease", crease()),
        ("socket", socket()),
        ("socket_ref", socket_ref()),
        ("attachment", attachment()),
        ("placement", placement()),
        ("skin", skin()),
        ("weights", weights()),
    ]
    .into_iter()
    .map(|(name, schema)| (name.to_owned(), schema.into_json()))
    .collect()
}

pub(super) fn axis() -> Schema {
    choice(AXES)
}

pub(super) fn kitbash_entries(defs: &Definitions) -> [Operation; 3] {
    let source = || req("source", text());
    let positive_length = || meters().with_keyword("exclusiveMinimum", json!(0));
    let (steps, step_fields) = cleanup_steps();
    let mut condition = entry(
        "condition_external",
        "Run an ordered sequence of mesh cleanup steps on an evaluated external scene",
        vec![source(), req("steps", steps)],
        json!({"source": "scan", "steps": [
            {"step": "remove_degenerates"},
            {"step": "weld_vertices"},
            {"step": "fix_infacing_normals"},
            {"step": "simplify", "target_ratio": 0.5, "max_error": 0.01},
            {"step": "recompute_normals", "smooth_angle_deg": 30, "recompute_tangents": true}
        ]}),
        defs,
    );
    condition.fields.extend(step_fields);
    let mut fit = entry(
        "fit_bounds",
        "Uniformly scale a shape using its evaluated bounds, with optional centering and grounding",
        vec![
            source(),
            opt(
                "target_extent_m",
                nullable(positive_length()).defaulted(json!(null)),
            ),
            opt(
                "fit_box_m",
                nullable(vector(3, positive_length())).defaulted(json!(null)),
            ),
            opt("center_xz", boolean().defaulted(json!(true))),
            opt("ground_y", boolean().defaulted(json!(true))),
        ],
        json!({"source": "body", "fit_box_m": [1, 2, 3], "ground_y": false}),
        defs,
    );
    fit.schema["allOf"] = require_one_value("target_extent_m", "fit_box_m");
    let proxy = entry(
        "collision_proxy",
        "Replace a shape with a closed box or capsule enclosing its evaluated bounds",
        vec![
            source(),
            opt("kind", choice(&["box", "capsule"]).defaulted(json!("box"))),
            opt(
                "margin_m",
                meters()
                    .with_keyword("minimum", json!(0))
                    .defaulted(json!(0)),
            ),
            opt(
                "segments",
                integer(64)
                    .with_keyword("minimum", json!(8))
                    .defaulted(json!(16)),
            ),
        ],
        json!({"source": "body", "kind": "capsule", "margin_m": 0.02, "segments": 16}),
        defs,
    );
    [condition, fit, proxy]
}

fn cleanup_steps() -> (Schema, Vec<Field>) {
    const STEPS: &[&str] = &[
        "remove_degenerates",
        "weld_vertices",
        "fix_infacing_normals",
        "simplify",
        "recompute_normals",
    ];
    let max_error = Schema::new(
        json!({
            "type": "number", "minimum": 0, "maximum": f64::from(f32::MAX),
            "description": "Maximum error in source mesh-local units",
            "anyOf": [{"const": 0}, {"exclusiveMinimum": f64::from(f32::from_bits(1)) / 2.0}]
        }),
        Dimension::Other,
    );
    let simplify = [
        (
            "steps.*.target_ratio",
            opt(
                "target_ratio",
                nullable(
                    scalar()
                        .with_keyword("exclusiveMinimum", json!(0))
                        .with_keyword("maximum", json!(1)),
                )
                .defaulted(json!(null)),
            ),
        ),
        (
            "steps.*.target_triangles",
            opt(
                "target_triangles",
                nullable(u32_count().with_keyword("minimum", json!(1))).defaulted(json!(null)),
            ),
        ),
        (
            "steps.*.max_error",
            opt("max_error", nullable(max_error).defaulted(json!(null))),
        ),
        (
            "steps.*.lock_boundaries",
            opt("lock_boundaries", boolean().defaulted(json!(true))),
        ),
        (
            "steps.*.lock_seams",
            opt("lock_seams", boolean().defaulted(json!(true))),
        ),
    ];
    let normals = [
        (
            "steps.*.smooth_angle_deg",
            opt(
                "smooth_angle_deg",
                nullable(
                    degrees()
                        .with_keyword("minimum", json!(0))
                        .with_keyword("maximum", json!(180)),
                )
                .defaulted(json!(null)),
            ),
        ),
        (
            "steps.*.overwrite_existing",
            opt("overwrite_existing", boolean().defaulted(json!(false))),
        ),
        (
            "steps.*.recompute_tangents",
            opt("recompute_tangents", boolean().defaulted(json!(false))),
        ),
    ];
    let mut fields = vec![req("step", choice(STEPS)).metadata_at("steps.*.step")];
    fields.extend(
        simplify
            .iter()
            .chain(&normals)
            .map(|(path, field)| field.metadata_at(path)),
    );
    let simplify = tagged(
        "step",
        "simplify",
        simplify.into_iter().map(|(_, field)| field),
    )
    .with_keyword(
        "allOf",
        require_one_value("target_ratio", "target_triangles"),
    );
    let steps = one_of([
        tagged("step", "remove_degenerates", []),
        tagged("step", "weld_vertices", []),
        tagged("step", "fix_infacing_normals", []),
        simplify,
        tagged(
            "step",
            "recompute_normals",
            normals.into_iter().map(|(_, field)| field),
        ),
    ]);
    let steps = array(steps)
        .with_keyword("minItems", json!(1))
        .with_keyword("maxItems", json!(32));
    (steps, fields)
}

fn require_one_value(first: &str, second: &str) -> Value {
    // Keep the field schemas on the tagged object for patch path lookup.
    let has_value = |name: &str| {
        json!({
            "required": [name], "properties": {(name): {"not": {"type": "null"}}}
        })
    };
    json!([{"oneOf": [has_value(first), has_value(second)]}])
}

fn transform() -> Schema {
    object([
        opt("translate", vector(3, meters()).defaulted(json!([0, 0, 0]))),
        opt(
            "rotate_deg",
            vector(3, degrees()).defaulted(json!([0, 0, 0])),
        ),
        opt("scale", vector(3, scalar()).defaulted(json!([1, 1, 1]))),
    ])
}

fn profile() -> Schema {
    object([
        req("outer", array(vector(2, meters()))),
        opt(
            "holes",
            array(array(vector(2, meters()))).defaulted(json!([])),
        ),
    ])
}

fn path() -> Schema {
    object([
        req("points", array(vector(3, meters()))),
        opt("closed", boolean().defaulted(json!(false))),
        opt(
            "up_hint",
            nullable(vector(3, scalar())).defaulted(json!(null)),
        ),
        opt("twist_deg", degrees().defaulted(json!(0))),
    ])
}

fn loft_section() -> Schema {
    object([
        req("profile", reference("profile")),
        opt("transform", reference("transform").defaulted(json!({}))),
        opt("seam_index", nullable(count()).defaulted(json!(null))),
    ])
}

fn face_selector() -> Schema {
    one_of([
        literal("all"),
        object([req(
            "facing",
            object([
                req("dir", vector(3, scalar())),
                req("angle_tol_deg", degrees()),
            ]),
        )]),
        object([req(
            "in_box",
            object([
                req("min", vector(3, meters())),
                req("max", vector(3, meters())),
            ]),
        )]),
        object([req("tag", text())]),
        object([req("material", u32_count())]),
        object([req(
            "area_gt",
            Schema::new(
                json!({"type": "number", "x-baozi-unit": "m²"}),
                Dimension::Other,
            ),
        )]),
        object([req("and", array(reference("face_selector")))]),
        object([req("or", array(reference("face_selector")))]),
        object([req("not", reference("face_selector"))]),
    ])
}

fn edge_selector() -> Schema {
    one_of([
        choice(&["all", "convex", "concave"]),
        object([req("dihedral_angle_gt", degrees())]),
        object([req(
            "face_tag",
            object([
                req("tag", text()),
                req("match_mode", choice(&["any", "both"])),
            ]),
        )]),
        object([req("and", array(reference("edge_selector")))]),
        object([req("or", array(reference("edge_selector")))]),
        object([req("not", reference("edge_selector"))]),
    ])
}

fn assertion() -> Schema {
    one_of([
        choice(&["none", "non_empty"]),
        object([req("exact_count", count())]),
    ])
}

fn deform() -> Schema {
    one_of([
        tagged(
            "kind",
            "bend",
            [
                req("axis", axis()),
                req("bend_axis", axis()),
                req("angle_deg", degrees()),
            ],
        ),
        tagged(
            "kind",
            "twist",
            [req("axis", axis()), req("angle_deg", degrees())],
        ),
        tagged(
            "kind",
            "taper",
            [
                req("axis", axis()),
                req("scale_start", vector(2, scalar())),
                req("scale_end", vector(2, scalar())),
            ],
        ),
    ])
}

fn crease() -> Schema {
    object([
        req("selector", reference("edge_selector")),
        req("weight", scalar()),
        opt("assertion", reference("assertion").defaulted(json!("none"))),
    ])
}

fn socket() -> Schema {
    object([
        req("name", text()),
        req("origin", vector(3, meters())),
        req("up", vector(3, scalar())),
        req("forward", vector(3, scalar())),
    ])
}

fn socket_ref() -> Schema {
    one_of([
        object([req("named", text())]),
        object([req(
            "anchor",
            choice(&[
                "center",
                "bottom_center",
                "top_center",
                "min_x",
                "max_x",
                "min_y",
                "max_y",
                "min_z",
                "max_z",
            ]),
        )]),
    ])
}

fn attachment() -> Schema {
    one_of([
        tagged("kind", "on_top", [opt("gap", meters().defaulted(json!(0)))]),
        tagged(
            "kind",
            "socket",
            [
                req("parent_socket", reference("socket_ref")),
                req("child_socket", reference("socket_ref")),
                opt("gap", meters().defaulted(json!(0))),
            ],
        ),
    ])
}

fn placement() -> Schema {
    object([
        req("source", text()),
        opt("name", nullable(text()).defaulted(json!(null))),
        opt("transform", reference("transform").defaulted(json!({}))),
        opt("ground", boolean().defaulted(json!(false))),
        opt("material", nullable(text()).defaulted(json!(null))),
        opt(
            "children",
            array(reference("placement")).defaulted(json!([])),
        ),
        opt(
            "attach",
            nullable(reference("attachment")).defaulted(json!(null)),
        ),
        opt("skin", nullable(reference("skin")).defaulted(json!(null))),
    ])
}

fn skin() -> Schema {
    object([
        req("skeleton", text()),
        req("weights", reference("weights")),
    ])
}

fn weights() -> Schema {
    one_of([
        tagged("kind", "rigid", [req("joint", text())]),
        tagged(
            "kind",
            "axis_gradient",
            [
                req("axis", vector(3, scalar())),
                req(
                    "stops",
                    array(object([req("coord", meters()), req("joint", text())])),
                ),
                opt("smoothstep", boolean().defaulted(json!(false))),
            ],
        ),
        tagged(
            "kind",
            "bone_proximity",
            [req("falloff", scalar()), req("max_influences", count())],
        ),
        tagged(
            "kind",
            "by_face_tag",
            [req("rules", map(text())), req("fallback_joint", text())],
        ),
    ])
}
