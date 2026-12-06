use std::collections::BTreeMap;

use baozi_model::recipe::text::{
    PathSegment, RecipeFormat, TextParseBudget, TextPosition, detect_recipe_format,
    parse_recipe_bzi, parse_recipe_bzi_with_params, parse_recipe_bzi_with_raw_params,
};
use baozi_model::recipe::{NodeDef, ParamValue, TemplateBudget};
use baozi_model::{ModelBudget, ModelErrorKind};

fn parse(source: &str) -> baozi_model::recipe::text::ParsedBziRecipe {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap()
}

#[test]
fn external_overrides_are_typed_and_merged_before_evaluating_defaults() {
    let source = "bzi 1\nparam d: float = 0.0\nparam n: int = 1\noverride n = 3\npart = box($(1 / d), $n, 1)";
    assert!(
        parse_error(source)
            .error
            .message
            .contains("division by zero")
    );
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let templates = TemplateBudget::default();
    let overrides = BTreeMap::from([("d".into(), ParamValue::Float(2.0))]);
    let typed =
        parse_recipe_bzi_with_params(source, &overrides, &budget, &limits, &templates).unwrap();

    let source_with_override = format!("{source}\noverride d = 0.0");
    let pairs = [("d".into(), "2".into())];
    let raw = parse_recipe_bzi_with_raw_params(
        &source_with_override,
        &pairs,
        &budget,
        &limits,
        &templates,
    )
    .unwrap();
    for parsed in [typed, raw] {
        assert_eq!(parsed.param_overrides["d"], ParamValue::Float(2.0));
        assert_eq!(parsed.param_overrides["n"], ParamValue::Int(3));
        let NodeDef::Box { size } = parsed.recipe().defs["part"] else {
            panic!("expected box");
        };
        assert_eq!(size, [0.5, 3.0, 1.0]);
    }
    let duplicate = [pairs[0].clone(), pairs[0].clone()];
    assert_eq!(
        parse_recipe_bzi_with_raw_params(source, &duplicate, &budget, &limits, &templates)
            .unwrap_err()
            .error
            .kind,
        ModelErrorKind::DuplicateName
    );
}

#[test]
fn errors_caused_by_external_overrides_locate_the_expression_operator() {
    let source = "bzi 1\nparam d: float = 2.0\npart = box($(1 / d), 1, 1)";
    parse(source);
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let templates = TemplateBudget::default();
    let typed = parse_recipe_bzi_with_params(
        source,
        &BTreeMap::from([("d".into(), ParamValue::Float(0.0))]),
        &budget,
        &limits,
        &templates,
    )
    .unwrap_err();
    let raw = parse_recipe_bzi_with_raw_params(
        source,
        &[("d".into(), "0".into())],
        &budget,
        &limits,
        &templates,
    )
    .unwrap_err();
    assert_eq!(typed, raw);
    assert!(typed.error.message.contains("division by zero"));
    let span = typed.span.unwrap();
    assert_eq!(&source[span.start..span.end], "/");
    assert_eq!(
        typed.position,
        Some(TextPosition {
            line: 3,
            column: 16
        })
    );
}

#[test]
fn folds_units_and_rewrites_expression_tokens_without_promoting_integer_literals() {
    let parsed = parse(
        "bzi 1\nparam w: float = 80mm [80mm..300mm]\n\
         override w = 100mm\n\
         material satin { normal_texture: {texture: tread, rotation_deg: 1rad} }\n\
         texture tread = brushed_metal { width: 2, height: 2, color_a: [0,0,0,1], color_b: [1,1,1,1], streaks: 2, seed: $(18446744073709551615) }\n\
         part = box(9mm, 2.5in, $(1m + 1e-3m + 9mm))\n\
         root { source: part, transform: {translate: [-10mm, $w, 1in]} }",
    );
    let NodeDef::Box { size } = &parsed.resolved.recipe.defs["part"] else {
        panic!("expected box");
    };
    assert_eq!(size[0].to_bits(), 0x3f826e978d4fdf3b);
    assert_eq!(size[1], 0.0635);
    assert!(parsed.template_json.contains("1.0 + 0.001 + 0.009"));
    assert!(parsed.template_json.contains("18446744073709551615"));
    assert_eq!(
        parsed.resolved.recipe.roots[0].transform.translate,
        [-0.01, 0.1, 0.0254]
    );
    assert_eq!(parsed.param_overrides["w"], ParamValue::Float(0.1));
}

#[test]
fn loop_order_and_builtin_call_identity_survive_lowering() {
    let parsed = parse(
        r#"bzi 1
           body = box(1, 1, 1)
           for max in 0..2 {
               part_{max} = box($(max(1, $max) + max), 1, 1) | tag_faces(all, "lug_{max}{{x}}")
           }
           root {source: body, name: first}
           root {source: body, children: [
               {source: body, name: first},
               for i in 0..2 { {source: part_{i}, name: "child_{i}"} },
               {source: body, name: last},
           ]}"#,
    );
    let recipe = &parsed.resolved.recipe;
    let NodeDef::Box { size } = recipe.defs["part_1.__pipe_0"] else {
        panic!("expected generated box");
    };
    assert_eq!(size[0], 2.0);
    let members = &recipe.roots[1].children;
    assert_eq!(
        members
            .iter()
            .map(|member| member.name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["first", "child_0", "child_1", "last"]
    );
    let origin = parsed
        .source_map
        .get(&[
            PathSegment::Key("defs".into()),
            PathSegment::Key("part_1.__pipe_0".into()),
            PathSegment::Key("size".into()),
            PathSegment::Index(0),
        ])
        .unwrap();
    assert_eq!(origin.loop_iterations, [1]);
    assert!(origin.expression_tokens.len() >= 7);
}

#[test]
fn detects_bom_once_and_pinpoints_rewritten_expression_errors() {
    assert_eq!(detect_recipe_format("\u{feff} \r\n{}"), RecipeFormat::Json);
    assert_eq!(
        detect_recipe_format("\u{feff}\u{feff}{}"),
        RecipeFormat::BziText
    );
    let source =
        "\u{feff}# comment\r\nbzi 1\r\nname = \"袋\"\r\n\"袋\" = box($(1m + missing), 1, 1)";
    let error = parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap_err();
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], "missing");
    let position = span.start_position(source).unwrap();
    assert_eq!((position.line, position.column), (4, 18));
}

fn parse_error(source: &str) -> baozi_model::recipe::text::TextError {
    let failure = || {
        parse_recipe_bzi(
            source,
            &ModelBudget::default(),
            &TextParseBudget::default(),
            &TemplateBudget::default(),
        )
        .unwrap_err()
    };
    let error = failure();
    assert_eq!(error, failure());
    error
}

#[test]
fn physical_suffixes_follow_field_dimensions_including_cleanup_and_motion() {
    let cases = [
        (
            "leaf = transform {source: base, transform: {rotate_deg: [1mm,0,0]}}",
            "1mm",
        ),
        ("leaf = cylinder(1m, 1m, 8mm)", "8mm"),
        ("leaf = cylinder(1m, 1m, $(8mm))", "8mm"),
        ("material mat {base_color: [1mm,0,0,1]}", "1mm"),
        (
            "material mat {normal_texture: {texture: tread, offset: [1mm,0]}}",
            "1mm",
        ),
        (
            "leaf = array_radial {source: base, count: 2, axis: [0,1mm,0], angle_deg: 1rad}",
            "1mm",
        ),
        ("leaf = paint(base, {area_gt: 1m}, mat)", "1m"),
        (
            "leaf = condition_external {source: base, steps: [simplify {target_ratio: 0.5, max_error: 1mm}]}",
            "1mm",
        ),
        (
            "leaf = condition_external {source: base, steps: [simplify {target_ratio: 1mm}]}",
            "1mm",
        ),
        (
            "leaf = condition_external {source: base, steps: [recompute_normals {smooth_angle_deg: 1mm}]}",
            "1mm",
        ),
        (
            "leaf = fit_bounds {source: base, target_extent_m: 1deg}",
            "1deg",
        ),
        (
            "motion spin {target: moving, start_time: 1mm, duration: 1, axis: [0,1,0], start_angle_deg: 0, angle_deg: 1rad}",
            "1mm",
        ),
        (
            "motion oscillate {target: moving, start_time: 0, duration: 1, channel: rotate {axis: [0,1,0]}, amplitude: 1mm, cycles: 1, phase_deg: 0}",
            "1mm",
        ),
        (
            "motion oscillate {target: moving, start_time: 0, duration: 1, channel: {kind: translate, axis: [0,1,0]}, amplitude: 1deg, cycles: 1, phase_deg: 0}",
            "1deg",
        ),
        (
            "motion oscillate {target: moving, start_time: 0, duration: 1, channel: scale {axis: [0,1,0]}, amplitude: 1cm, cycles: 1, phase_deg: 0}",
            "1cm",
        ),
    ];
    for (body, bad_unit) in cases {
        let source = format!("bzi 1\n{body}");
        let error = parse_error(&source);
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], bad_unit, "{body}: {error}");
        assert!(error.error.message.contains("suffix"), "{error}");
    }

    let parsed = parse(
        r#"bzi 1
        base = external_part(scan)
        leaf = condition_external {source: base, steps: [remove_degenerates {}, simplify {target_ratio: 0.5, max_error: 0.02}, recompute_normals {smooth_angle_deg: 1rad}]}
            | fit_bounds {fit_box_m: [80mm, 2.5in, 3m]}
            | collision_proxy {margin_m: 1cm}
        motion oscillate {target: moving, start_time: 0, duration: 1, channel: translate {axis: [0,1,0]}, amplitude: 9mm, cycles: 1, phase_deg: 1rad}
        animation {target: moving, timestamps: [0,1], values: {translation: [[9mm,2.5in,0m],[1e-3m,1in,-0.0]]}}
        "#,
    );
    let recipe = parsed.recipe();
    let NodeDef::ConditionExternal { steps, .. } = &recipe.defs["leaf.__pipe_0"] else {
        panic!("expected cleanup");
    };
    let baozi_model::ExternalCleanupStep::RecomputeNormals {
        smooth_angle_deg: Some(angle),
        ..
    } = steps[2]
    else {
        panic!("expected normals");
    };
    assert_eq!(angle.to_bits(), (180.0 / std::f64::consts::PI).to_bits());
    let baozi_model::recipe::TrackValues::Translation(samples) = &recipe.animations[0].values
    else {
        panic!("expected translation");
    };
    assert_eq!(samples[0][0].to_bits(), (0.009_f64 as f32).to_bits());
    assert_eq!(samples[0][1].to_bits(), (0.0635_f64 as f32).to_bits());
    let baozi_model::recipe::MotionDef::Oscillate { amplitude, .. } = recipe.motions[0] else {
        panic!("expected motion");
    };
    assert_eq!(amplitude.to_bits(), 0x3f826e978d4fdf3b);
}

#[test]
fn typed_override_variants_and_declared_dimension_are_independent() {
    let parsed = parse(
        r#"bzi 1
        param old: uint = 0
        param exact: uint = 0
        param huge: uint = 0
        param signed: int = -2
        param distance: float = 1cm [0mm..1m]
        param flag: bool = false
        param label: string = "null"
        override old = int(1)
        override exact = uint(1)
        override huge = uint(18446744073709551615)
        override signed = int(-9223372036854775808)
        override distance = float(-0.0m)
        override flag = bool(true)
        override label = string("true")
        name = $label"#,
    );
    assert_eq!(parsed.param_overrides["old"], ParamValue::Int(1));
    assert_eq!(parsed.param_overrides["exact"], ParamValue::Uint(1));
    assert_eq!(parsed.param_overrides["huge"], ParamValue::Uint(u64::MAX));
    assert_eq!(parsed.param_overrides["signed"], ParamValue::Int(i64::MIN));
    let ParamValue::Float(zero) = parsed.param_overrides["distance"] else {
        panic!("expected float");
    };
    assert_eq!(zero.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(parsed.param_overrides["flag"], ParamValue::Bool(true));
    assert_eq!(parsed.recipe().name.as_deref(), Some("true"));

    for source in [
        "bzi 1\nparam d: float = 1m [0deg..2m]",
        "bzi 1\nparam d: float = 1m\noverride d = 2deg",
        "bzi 1\nparam d: float = 1\noverride d = 2m",
        "bzi 1\nparam d: float = 1m\noverride d = float(2rad)",
    ] {
        assert!(parse_error(source).error.message.contains("suffix"));
    }
    assert_eq!(
        parse_error("bzi 1\nparam p: int = 0\noverride p = 1\noverride p = 2")
            .error
            .kind,
        baozi_model::ModelErrorKind::DuplicateName
    );
}

#[test]
fn bare_negative_zero_is_integer_and_explicit_float_retains_its_sign() {
    let parsed = parse("bzi 1\nparam n: int = -0\nparam x: float = 0.0\noverride x = float(-0.0)");
    assert_eq!(parsed.resolved.resolved_params["n"], ParamValue::Int(0));
    let ParamValue::Float(value) = parsed.param_overrides["x"] else {
        panic!("expected float");
    };
    assert_eq!(value.to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn unit_literals_reject_subnormals_and_underflow_but_allow_true_zero() {
    for literal in ["1e-310m", "1e-400m"] {
        let source = format!("bzi 1\npart = box({literal}, 1, 1)");
        let error = parse_error(&source);
        assert_eq!(error.error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.error.message.contains("underflows"));
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], literal);
    }

    let parsed = parse(
        "bzi 1\npart = box(9mm, 1, 1)\nroot {source: part, transform: {translate: [0m, -0.0m, 1e-310]}}",
    );
    let NodeDef::Box { size } = parsed.recipe().defs["part"] else {
        panic!("expected box");
    };
    assert_eq!(size[0].to_bits(), 0.009_f64.to_bits());
    let template: serde_json::Value = serde_json::from_str(&parsed.template_json).unwrap();
    let translate = &template["roots"][0]["transform"]["translate"];
    assert_eq!(translate[0].as_f64().unwrap().to_bits(), 0.0_f64.to_bits());
    assert_eq!(
        translate[1].as_f64().unwrap().to_bits(),
        (-0.0_f64).to_bits()
    );
    assert!(parsed.recipe().roots[0].transform.translate[2].is_subnormal());
}

#[test]
fn curated_positional_calls_and_socket_shortcuts_lower_without_ambiguity() {
    let parsed = parse(
        r#"bzi 1
        base = box([1,2,3])
        bevel = chamfered_box(1, 2, 3, 1mm)
        cone_part = cone(1, 2, 16)
        straight = cylinder(1, 2, 16)
        tapered = cylinder(1, 0.5, 2, 16)
        sphere_part = sphere(1, 16, 8)
        capsule_part = capsule(1, 2, 16, 8)
        torus_part = torus(1, 0.5, 16, 8)
        painted = paint(base, all, mat)
        tagged = tag_faces(painted, all, "false")
        mirrored = mirror(tagged, x)
        imported = external_part("null")
        booleanable = external_solid("true")
        root {source: base, children: [
            {source: base, attach: socket(anchor(top_center), "bottom_center", 2mm)},
            {source: base, attach: socket(top_center, named(bottom_center))},
            {source: base, attach: socket({anchor: top_center}, {named: top_center})},
            {source: base, attach: on_top},
            {source: base, attach: on_top(3mm)}
        ]}"#,
    );
    let value: serde_json::Value = serde_json::from_str(&parsed.template_json).unwrap();
    assert_eq!(value["defs"]["straight"]["radius_top"], 1);
    assert_eq!(value["defs"]["tapered"]["radius_top"], 0.5);
    assert_eq!(value["defs"]["tagged"]["tag"], "false");
    assert_eq!(value["defs"]["booleanable"]["logical_ref"], "true");
    let children = value["roots"][0]["children"].as_array().unwrap();
    let expected = [
        serde_json::json!({"kind":"socket", "parent_socket":{"anchor":"top_center"}, "child_socket":{"named":"bottom_center"}, "gap":0.002}),
        serde_json::json!({"kind":"socket", "parent_socket":{"named":"top_center"}, "child_socket":{"named":"bottom_center"}}),
        serde_json::json!({"kind":"socket", "parent_socket":{"anchor":"top_center"}, "child_socket":{"named":"top_center"}}),
        serde_json::json!({"kind":"on_top"}),
        serde_json::json!({"kind":"on_top", "gap":0.003}),
    ];
    for (child, expected) in children.iter().zip(expected) {
        assert_eq!(child["attach"], expected);
    }
}

#[test]
fn pipe_and_loop_conflicts_are_rejected_before_expansion() {
    use baozi_model::ModelErrorKind::{BudgetExceeded, DuplicateName, InvalidRecipe};
    let cases = [
        (
            "bzi 1\nleaf = box(1,1,1) | paint(base,all,mat)",
            InvalidRecipe,
        ),
        (
            "bzi 1\nleaf = box(1,1,1) | mirror {source: base, axis: x}",
            InvalidRecipe,
        ),
        (
            "bzi 1\nleaf = box(1,1,1) | group {children: []}",
            InvalidRecipe,
        ),
        (
            "bzi 1\nleaf.__pipe_0 = box(1,1,1)\nleaf = box(1,1,1) | mirror(x)",
            DuplicateName,
        ),
        (
            "bzi 1\nfor i in 0..2 {leaf_{i} = box(1,1,1) | mirror(x)}\n\"leaf_1.__pipe_0\" = box(1,1,1)",
            DuplicateName,
        ),
        ("bzi 1\nfor i in 0..1 {}\nparam i: int = 0", InvalidRecipe),
        ("bzi 1\nfor i in 0..1 {for i in 0..1 {}}", InvalidRecipe),
        ("bzi 1\nfor i in 0mm..1 {}", InvalidRecipe),
        ("bzi 1\nfor i in 0..257 {}", BudgetExceeded),
        ("bzi 1\nfor i in 0..256 {for j in 0..16 {}}", BudgetExceeded),
        (
            "bzi 1\nfor a in 0..256 {for b in 0..256 {for c in 0..256 {}}}",
            BudgetExceeded,
        ),
    ];
    for (source, kind) in cases {
        let error = parse_error(source);
        assert_eq!(error.error.kind, kind, "{source}: {error}");
    }
    parse("bzi 1\nfor i in 0..256 {for j in 0..15 {}}\nfor a in 2..2 {}");
}

#[test]
fn loops_expand_in_place_in_root_and_group_arrays() {
    let parsed = parse(
        r#"bzi 1
        base = box(1,1,1)
        g = group {children: [
            {source: base, name: before},
            for i in 0..2 { for j in 0..2 { root {source: base, name: "lug_{i}_{j}", transform: {translate: [$i, j, $(i*2+j)]}} } },
            {source: base, name: after}
        ]}
        root {source: g, name: a}
        roots [for i in 1..3 {{source: base, name: "r_{i}"}}, {source: base, name: b}]
        root {source: base, name: c}"#,
    );
    let roots = &parsed.recipe().roots;
    let names = |nodes: &[baozi_model::recipe::InstanceNode]| {
        nodes
            .iter()
            .map(|node| node.name.clone().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(roots), ["a", "r_1", "r_2", "b", "c"]);
    let NodeDef::Group { children } = &parsed.recipe().defs["g"] else {
        panic!("expected group");
    };
    assert_eq!(
        names(children),
        [
            "before", "lug_0_0", "lug_0_1", "lug_1_0", "lug_1_1", "after"
        ]
    );
    assert_eq!(children[4].transform.translate, [1.0, 1.0, 3.0]);
    let path = [
        PathSegment::Key("defs".into()),
        PathSegment::Key("g".into()),
        PathSegment::Key("children".into()),
        PathSegment::Index(4),
        PathSegment::Key("name".into()),
    ];
    assert_eq!(
        parsed.source_map.get(&path).unwrap().loop_iterations,
        [1, 1]
    );
}

#[test]
fn structured_spans_use_decoded_keys_array_indices_and_compile_origins() {
    let source = "\u{feff}bzi 1\r\n\"袋\" = condition_external {source: scan, steps: [simplify {target_ratio: 0.5, target_triangles: \"bad\"}]}";
    let error = parse_error(source);
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], "\"bad\"");
    assert_eq!(
        error.path,
        [
            PathSegment::Key("defs".into()),
            PathSegment::Key("袋".into()),
            PathSegment::Key("steps".into()),
            PathSegment::Index(0),
            PathSegment::Key("target_triangles".into())
        ]
    );
    assert_eq!(error.position, span.start_position(source));

    let source = r#"bzi 1
        "a.b/c" = box {size: [1,2,3], "\u0073ize": [1,2,3]}"#;
    let error = parse_error(source);
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], r#""\u0073ize""#);

    let source = "bzi 1\nbase = box(1,1,1) | fit_bounds {target_extent_m: 0}\nroot {source: base}";
    let parsed = parse(source);
    let error = parsed
        .compile(
            source,
            &ModelBudget::default(),
            &baozi_model::CompileOptions::default(),
            &mut baozi_model::external::NoopAssetResolver,
            baozi_model::csg::CsgControl::default(),
        )
        .unwrap_err();
    let span = error.span.unwrap();
    assert_eq!(
        &source[span.start..span.end],
        "fit_bounds {target_extent_m: 0}"
    );

    let source = "bzi 1\nroot {source: missing, name: placement}";
    let error = parse(source)
        .compile(
            source,
            &ModelBudget::default(),
            &baozi_model::CompileOptions::default(),
            &mut baozi_model::external::NoopAssetResolver,
            baozi_model::csg::CsgControl::default(),
        )
        .unwrap_err();
    let span = error.span.unwrap();
    assert_eq!(
        &source[span.start..span.end],
        "{source: missing, name: placement}"
    );
}

#[test]
fn model_errors_distinguish_definitions_placements_and_materials_with_same_name() {
    let compile = |source: &str| {
        parse(source)
            .compile(
                source,
                &ModelBudget::default(),
                &baozi_model::CompileOptions::default(),
                &mut baozi_model::external::NoopAssetResolver,
                baozi_model::csg::CsgControl::default(),
            )
            .unwrap_err()
    };
    let source =
        "bzi 1\npart = box(1,1,1)\nroot {source: part}\nroot {source: part, attach: on_top}";
    let placement = compile(source);
    assert_eq!(placement.error.node.as_deref(), Some("part"));
    assert_eq!(
        placement.path,
        [PathSegment::Key("roots".into()), PathSegment::Index(1)]
    );
    assert_eq!(
        placement.position,
        Some(TextPosition { line: 4, column: 6 })
    );

    let def = compile("bzi 1\npart = box(0,1,1)\nroot {source: part}");
    assert_eq!(def.error.node.as_deref(), Some("part"));
    assert_eq!(
        def.path,
        [
            PathSegment::Key("defs".into()),
            PathSegment::Key("part".into())
        ]
    );
    assert_eq!(def.position, Some(TextPosition { line: 2, column: 8 }));

    let source = "bzi 1\npart = box(1,1,1)\ng = group {children: [\n{source: part},\n{source: part, attach: on_top}]}\nroot {source: g}";
    let group = compile(source);
    assert_eq!(group.error.node.as_deref(), Some("part"));
    assert_eq!(
        group.path,
        [
            PathSegment::Key("defs".into()),
            PathSegment::Key("g".into()),
            PathSegment::Key("children".into()),
            PathSegment::Index(1)
        ]
    );
    assert_eq!(group.position, Some(TextPosition { line: 5, column: 1 }));

    let invalid_factor = parse_error("bzi 1\npart = box(1,1,1)\nmaterial part {metallic: 2.0}");
    let missing_texture =
        compile("bzi 1\npart = box(1,1,1)\nmaterial part {normal_texture: {texture: missing}}");
    for material in [invalid_factor, missing_texture] {
        assert_eq!(material.error.node.as_deref(), Some("part"));
        assert_eq!(
            material.path,
            [
                PathSegment::Key("materials".into()),
                PathSegment::Key("part".into())
            ]
        );
        assert_eq!(
            material.position,
            Some(TextPosition {
                line: 3,
                column: 15
            })
        );
    }
}

#[test]
fn structured_error_subjects_select_exact_origins_and_preserve_inner_context() {
    use baozi_model::ModelError;

    let source = "bzi 1\npart = box(1,1,1)\ng = group {children: [{source: part, children: [{source: part}]}]}";
    let parsed = parse(source);
    let placement = parsed.annotate_error(
        ModelError::new(ModelErrorKind::InvalidRecipe, "invalid placement")
            .at_placement("part", Some("g"), &[0, 0])
            .at_definition("g"),
    );
    assert_eq!(placement.error.node.as_deref(), Some("part"));
    let span = placement.span.unwrap();
    assert_eq!(&source[span.start..span.end], "{source: part}");
}

#[test]
fn errors_in_expanded_expressions_include_the_active_loop_values() {
    let source = "bzi 1\nfor i in 2..4 {\n  for j in 0..2 {\n    part_{i}_{j} = box($(1 / (i - j - 1)), 1, 1)\n  }\n}";
    let error = parse_error(source);
    assert!(error.error.message.contains("division by zero"));
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], "/");
    assert_eq!(error.loop_iterations, [2, 1]);
    assert!(error.to_string().contains("loop iterations [2, 1]"));
}

#[test]
fn lowered_json_budget_stops_expansion_before_later_invalid_entries() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget {
        max_lowered_json_bytes: 96,
        ..TextParseBudget::for_model(&budget)
    };
    for (source, later_error) in [
        (
            "bzi 1\nfor i in 0..256 { part_{i} = box(1,1,1) }\npart_255 = box(1,1,1)",
            ModelErrorKind::DuplicateName,
        ),
        (
            "bzi 1\nroots [for i in 0..256 {{source: part, name: child_{i}}}, invalid {source: part}]",
            ModelErrorKind::InvalidRecipe,
        ),
    ] {
        assert_eq!(parse_error(source).error.kind, later_error);
        let error =
            parse_recipe_bzi(source, &budget, &limits, &TemplateBudget::default()).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
        assert!(error.error.message.contains("lowered JSON bytes"));
        assert_eq!(error.loop_iterations, [1]);
    }
}

#[test]
fn bounded_canonical_json_checks_output_larger_than_the_lowered_document() {
    let budget = ModelBudget {
        max_recipe_bytes: 20,
        ..ModelBudget::default()
    };
    let parsed = parse_recipe_bzi(
        "bzi 1",
        &budget,
        &TextParseBudget::for_model(&budget),
        &TemplateBudget::default(),
    )
    .unwrap();
    assert_eq!(parsed.template_json.len(), 20);
    assert_eq!(
        parsed
            .recipe()
            .to_canonical_json_bounded(&budget)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    assert_eq!(
        parsed
            .recipe()
            .to_canonical_json_bounded(&ModelBudget::default())
            .unwrap(),
        parsed.recipe().to_canonical_json().unwrap()
    );
}

#[test]
fn text_and_lowered_json_depths_are_bounded_on_the_normal_stack() {
    let nested = format!("bzi 1\nname = {}0{}", "[".repeat(255), "]".repeat(255));
    assert_eq!(
        parse_error(&nested).error.kind,
        baozi_model::ModelErrorKind::BudgetExceeded
    );
    let nested = format!(
        "bzi 1\nleaf = tag_faces {{source: base, tag: part, selector: {}all{}}}",
        "{not:".repeat(253),
        "}".repeat(253)
    );
    assert_eq!(
        parse_error(&nested).error.kind,
        baozi_model::ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn simultaneously_live_source_and_expanded_buffers_use_one_memory_budget() {
    let source = "bzi 1\nfor i in 0..16 { leaf_{i} = box(1,1,1) | mirror(x) }";
    let budget = ModelBudget {
        max_memory_bytes: 512 * 1024,
        ..ModelBudget::default()
    };
    let limits = TextParseBudget::for_model(&budget);
    let run = |text: &str| parse_recipe_bzi(text, &budget, &limits, &TemplateBudget::default());
    assert!(run(source).is_ok());
    let padded = format!("#{}\n{source}", "x".repeat(budget.max_memory_bytes - 4096));
    assert!(padded.len() < budget.max_memory_bytes);
    let error = run(&padded).unwrap_err();
    assert_eq!(
        error.error.kind,
        baozi_model::ModelErrorKind::BudgetExceeded
    );
    assert!(error.error.message.contains("memory"));
}

#[test]
fn deeply_nested_empty_loops_fit_on_the_normal_stack() {
    let mut source = String::from("bzi 1\n");
    for i in 0..250 {
        use std::fmt::Write;
        write!(&mut source, "for v{i} in 0..1 {{").unwrap();
    }
    source.push_str(&"}".repeat(250));
    parse(&source);
}

#[test]
fn value_keywords_and_expression_rewriting_keep_lexical_boundaries() {
    for source in [
        "bzi 1\nleaf = box($(1m.5),1,1)",
        "bzi 1\nleaf = box($(1e0.5),1,1)",
        "bzi 1\nscan = external_part(asset) | condition_external {steps:[true {}]}",
    ] {
        assert_eq!(
            parse_error(source).error.kind,
            baozi_model::ModelErrorKind::InvalidRecipe
        );
    }

    let source = r#"bzi 1
        leaf = box({"$expr":"missing + 1"},1,1)"#;
    let error = parse_error(source);
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], r#""missing + 1""#);
    assert_eq!(error.path.last(), Some(&PathSegment::Key("$expr".into())));
}

#[test]
fn adjacent_expression_operands_cannot_merge_after_rewriting() {
    for (expression, offending) in [("1$i", "$i"), ("$i$j", "$j"), ("1$e2", "$e2")] {
        let source = format!(
            "bzi 1\nfor i in 1..2 {{ for j in 2..3 {{ leaf = box($({expression}),1,1) }} }}"
        );
        let error = parse_error(&source);
        assert_eq!(error.error.kind, baozi_model::ModelErrorKind::InvalidRecipe);
        assert_eq!(error.loop_iterations, [1, 2]);
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], offending);
    }
}
