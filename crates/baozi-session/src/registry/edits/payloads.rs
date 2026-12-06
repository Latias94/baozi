use serde_json::json;

use crate::registry::Dimension;
use crate::registry::nodes::schema::*;

pub(super) fn definitions() -> Definitions {
    [
        ("material", material()),
        ("texture_slot", texture_slot()),
        ("texture", texture()),
        ("height_source", height_source()),
        ("skeleton", skeleton()),
        ("animation", animation()),
        ("motion", motion()),
    ]
    .into_iter()
    .map(|(name, schema)| (name.to_owned(), schema.into_json()))
    .collect()
}

pub(super) fn param_value() -> Schema {
    let typed = |kind: &str, value: serde_json::Value| {
        json!({"type": "object", "required": ["kind", "value"], "additionalProperties": false,
            "properties": {"kind": {"const": kind}, "value": value}})
    };
    Schema::new(
        json!({"anyOf": [
            {"type": ["number", "boolean", "string"]},
            typed("int", json!({"type": "integer", "minimum": i64::MIN, "maximum": i64::MAX})),
            typed("uint", json!({"type": "integer", "minimum": 0, "maximum": u64::MAX})),
            typed("float", json!({"type": "number"})),
            typed("bool", json!({"type": "boolean"})),
            typed("string", json!({"type": "string"}))
        ]}),
        Dimension::Other,
    )
}

pub(super) fn recipe() -> Schema {
    let raw_object = || Schema::new(json!({"type": "object"}), Dimension::Other);
    // The raw Recipe v1 payload admits template markers in model-defined positions.
    // The model parser checks those positions and interprets each parameter declaration.
    object([
        req(
            "schema_version",
            Schema::new(json!({"type": "integer", "const": 1}), Dimension::Count),
        ),
        opt(
            "name",
            Schema::new(
                json!({"type": ["string", "null", "object"]}),
                Dimension::Text,
            ),
        ),
        opt("params", map(raw_object())),
        opt("defs", map(raw_object())),
        opt("materials", map(raw_object())),
        opt("textures", map(raw_object())),
        opt("skeletons", map(raw_object())),
        opt("roots", array(raw_object())),
        opt("animations", array(raw_object())),
        opt("motions", array(raw_object())),
    ])
}

pub(super) fn compile_profile() -> Schema {
    object([
        opt(
            "default_engine",
            choice(&["auto", "exact", "robust"]).defaulted(json!("auto")),
        ),
        opt(
            "validate_f32_export_precision",
            boolean().defaulted(json!(false)),
        ),
        opt("smooth_angle_deg", degrees().defaulted(json!(45.0))),
        opt("check_coarse_overlap", boolean().defaulted(json!(false))),
        opt("embed_mating_metadata", boolean().defaulted(json!(false))),
    ])
}

pub(super) fn root_target(append: bool) -> Schema {
    let mut variants = vec![
        object([req("index", count())]),
        object([req("name", text())]),
    ];
    if append {
        variants.push(literal("append"));
    }
    one_of(variants)
}

fn material() -> Schema {
    let mut fields = vec![
        opt(
            "base_color",
            vector(4, scalar()).defaulted(json!([1, 1, 1, 1])),
        ),
        opt("metallic", scalar().defaulted(json!(0))),
        opt("roughness", scalar().defaulted(json!(1))),
        opt("emissive", vector(3, scalar()).defaulted(json!([0, 0, 0]))),
        opt("double_sided", boolean().defaulted(json!(false))),
        opt("unlit", nullable(boolean()).defaulted(json!(null))),
        opt(
            "alpha_mode",
            nullable(one_of([
                tagged("mode", "opaque", []),
                tagged(
                    "mode",
                    "mask",
                    [opt("cutoff", scalar().defaulted(json!(0.5)))],
                ),
                tagged("mode", "blend", []),
            ]))
            .defaulted(json!(null)),
        ),
    ];
    fields.extend(
        [
            "emissive_strength",
            "ior",
            "transmission",
            "clearcoat",
            "clearcoat_roughness",
            "normal_scale",
            "occlusion_strength",
        ]
        .map(|name| opt(name, nullable(scalar()).defaulted(json!(null)))),
    );
    fields.extend(
        [
            "base_color_texture",
            "metallic_roughness_texture",
            "normal_texture",
            "emissive_texture",
            "occlusion_texture",
        ]
        .map(|name| {
            opt(
                name,
                nullable(reference("texture_slot")).defaulted(json!(null)),
            )
        }),
    );
    object(fields)
}

fn texture_slot() -> Schema {
    object([
        req("texture", text()),
        opt("uv_set", u32_count().defaulted(json!(0))),
        opt("offset", vector(2, scalar()).defaulted(json!([0, 0]))),
        opt("rotation_deg", degrees().defaulted(json!(0))),
        opt("scale", vector(2, scalar()).defaulted(json!([1, 1]))),
    ])
}

fn texture() -> Schema {
    let texture = |kind, fields: Vec<Property>| {
        tagged(
            "kind",
            kind,
            [req("width", u32_count()), req("height", u32_count())]
                .into_iter()
                .chain(fields),
        )
    };
    let colors = || {
        [
            req("color_a", vector(4, scalar())),
            req("color_b", vector(4, scalar())),
        ]
    };
    let axis = || opt("axis", choice(&["u", "v"]).defaulted(json!("u")));
    let tiles = || req("tiles", vector(2, u32_count()));
    let streaks = || req("streaks", u32_count());
    let seed = || req("seed", integer(u64::MAX));
    one_of([
        texture("checker", colors().into_iter().chain([tiles()]).collect()),
        texture(
            "stripes",
            colors()
                .into_iter()
                .chain([req("count", u32_count()), axis()])
                .collect(),
        ),
        texture(
            "grid",
            colors()
                .into_iter()
                .chain([tiles(), req("line_width", scalar())])
                .collect(),
        ),
        texture("gradient", colors().into_iter().chain([axis()]).collect()),
        texture(
            "brushed_metal",
            colors().into_iter().chain([streaks(), seed()]).collect(),
        ),
        texture(
            "brick",
            vec![
                req("brick_color", vector(4, scalar())),
                req("mortar_color", vector(4, scalar())),
                tiles(),
                req("mortar_width", scalar()),
            ],
        ),
        texture(
            "metallic_roughness",
            ["occlusion", "roughness", "metallic"]
                .map(|name| req(name, scalar()))
                .into(),
        ),
        texture(
            "normal_map",
            vec![
                req("height_source", reference("height_source")),
                opt("strength", scalar().defaulted(json!(1))),
            ],
        ),
    ])
}

fn height_source() -> Schema {
    one_of([
        tagged("kind", "sine", [req("cycles", vector(2, u32_count()))]),
        tagged(
            "kind",
            "brushed_metal",
            [req("streaks", u32_count()), req("seed", integer(u64::MAX))],
        ),
    ])
}

fn skeleton() -> Schema {
    object([req(
        "joints",
        array(object([
            req("name", text()),
            opt("parent", nullable(text()).defaulted(json!(null))),
            opt("transform", reference("transform").defaulted(json!({}))),
        ])),
    )])
}

fn seconds() -> Schema {
    Schema::new(
        json!({"type": "number", "x-baozi-unit": "s"}),
        Dimension::Other,
    )
}

fn animation() -> Schema {
    object([
        opt("clip", nullable(text()).defaulted(json!(null))),
        req("target", text()),
        req("timestamps", array(seconds())),
        opt(
            "interpolation",
            choice(&["linear", "step", "slerp"]).defaulted(json!("linear")),
        ),
        req(
            "values",
            one_of([
                object([req("translation", array(vector(3, meters())))]),
                object([req("rotation", array(vector(4, scalar())))]),
                object([req("scale", array(vector(3, scalar())))]),
                object([req(
                    "axis_angle_deg",
                    object([
                        req("axis", vector(3, scalar())),
                        req("angles_deg", array(degrees())),
                    ]),
                )]),
                object([req(
                    "euler_deg",
                    object([
                        req("order", choice(&["xyz", "xzy", "yxz", "yzx", "zxy", "zyx"])),
                        req("values", array(vector(3, degrees()))),
                    ]),
                )]),
            ]),
        ),
    ])
}

fn motion() -> Schema {
    let motion = |kind, fields: Vec<Property>| {
        tagged(
            "kind",
            kind,
            [
                opt("clip", nullable(text()).defaulted(json!(null))),
                req("target", text()),
                req("start_time", seconds()),
                req("duration", seconds()),
                opt(
                    "extrapolation",
                    choice(&["clamp", "repeat", "ping_pong"]).defaulted(json!("clamp")),
                ),
            ]
            .into_iter()
            .chain(fields),
        )
    };
    let axis = || req("axis", vector(3, scalar()));
    one_of([
        motion(
            "spin",
            vec![
                axis(),
                req("start_angle_deg", degrees()),
                req("angle_deg", degrees()),
                opt("max_step_deg", degrees().defaulted(json!(45))),
            ],
        ),
        motion(
            "oscillate",
            vec![
                req(
                    "channel",
                    one_of(
                        ["rotate", "translate", "scale"].map(|kind| tagged("kind", kind, [axis()])),
                    ),
                ),
                req(
                    "amplitude",
                    Schema::new(
                        json!({"type": "number", "description": "Degrees for rotation, meters for translation, or a fraction for scale"}),
                        Dimension::Other,
                    ),
                ),
                req("cycles", scalar()),
                req("phase_deg", degrees()),
                opt("samples_per_cycle", count().defaulted(json!(16))),
            ],
        ),
        motion(
            "orbit",
            vec![
                req("center", vector(3, meters())),
                axis(),
                req("angle_deg", degrees()),
                req("orient_to_tangent", boolean()),
                opt("samples", count().defaulted(json!(24))),
            ],
        ),
    ])
}
