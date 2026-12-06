use serde_json::json;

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
                crate::registry::Dimension::Other,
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
