use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextParseBudget, check_recipe_bzi, format_recipe_bzi,
    format_source_bzi, format_template_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{NodeDef, ParamValue, TemplateBudget};
use baozi_model::selector::{EdgeSelector, SelectorAssertion};
use baozi_model::{ModelBudget, ModelErrorKind, Recipe, RecipeBuilder};
use serde_json::Value;

fn parse(source: &str, budget: &ModelBudget, limits: &TextParseBudget) -> ParsedBziRecipe {
    parse_recipe_bzi(source, budget, limits, &TemplateBudget::default()).unwrap()
}

fn assert_identity(expected: &Recipe, actual: &Recipe) {
    assert_eq!(
        expected.to_canonical_json().unwrap(),
        actual.to_canonical_json().unwrap()
    );
    assert_eq!(expected.digest().unwrap(), actual.digest().unwrap());
}

fn roundtrip(recipe: &Recipe) -> String {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let source = format_recipe_bzi(recipe, &budget, &limits).unwrap();
    let parsed = parse(&source, &budget, &limits);
    assert_identity(recipe, &parsed.resolved.recipe);
    assert!(!parsed.resolved.had_template_markers);
    assert_eq!(
        source,
        format_recipe_bzi(&parsed.resolved.recipe, &budget, &limits).unwrap()
    );
    source
}

const BEND_SOURCE: &str = "bzi 1\nbody = box(8m, 1m, 1m)\n";
const LEGACY_BEND: &str =
    "bent = deform { source: body, kind: bend, axis: x, bend_axis: z, angle: 90deg, segments: 4 }";

#[test]
fn legacy_bend_canonical_json_and_digest_are_stable() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let original = parse(&format!("{BEND_SOURCE}{LEGACY_BEND}"), &budget, &limits);
    assert_eq!(
        original.recipe().to_canonical_json().unwrap(),
        concat!(
            r#"{"animations":[],"defs":{"bent":{"deform":{"angle_deg":90.0,"axis":"x","bend_axis":"z","kind":"bend"},"#,
            r#""op":"deform","segments":4,"source":"body"},"body":{"op":"box","size":[8.0,1.0,1.0]}},"#,
            r#""materials":{},"name":null,"roots":[],"schema_version":1,"up_axis":"pos_z"}"#,
        )
    );
    assert_eq!(
        original.recipe().digest().unwrap(),
        "69bad22567d35e4db95d45d21fd25e8c6626f1a0517dff57a2a5d121a385330c"
    );
    let explicit = LEGACY_BEND.replace("kind: bend", "kind: bend, anchor: start");
    for definition in [
        explicit.as_str(),
        "bent = body | deform(anchor = start, kind = bend, axis = x, bend_axis = z, angle = 90deg, segments = 4)",
    ] {
        let parsed = parse(&format!("{BEND_SOURCE}{definition}"), &budget, &limits);
        assert_eq!(original.template_json, parsed.template_json);
        assert_identity(original.recipe(), parsed.recipe());
    }
}

#[test]
fn centered_bend_spellings_format_to_the_same_canonical_recipe() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let canonical = LEGACY_BEND.replace("kind: bend", "kind: bend_centered");
    let expected = parse(&format!("{BEND_SOURCE}{canonical}"), &budget, &limits);
    for definition in [
        canonical.clone(),
        LEGACY_BEND.replace("kind: bend", "kind: bend, anchor: center"),
        canonical.replace("kind: bend_centered", "kind: bend_centered, anchor: center"),
        "bent = body | deform(kind = bend, anchor = center, axis = x, bend_axis = z, angle = 90deg, segments = 4)".into(),
        "bent = deform(source = body, kind = bend_centered, axis = x, bend_axis = z, angle = 90deg, segments = 4)".into(),
        "bent = deform { source: body, deform: bend { anchor: center, axis: x, bend_axis: z, angle: 90deg }, segments: 4 }".into(),
    ] {
        let parsed = parse(&format!("{BEND_SOURCE}{definition}"), &budget, &limits);
        assert_eq!(expected.template_json, parsed.template_json);
        assert_identity(expected.recipe(), parsed.recipe());
        let report = check_bend_source(&format!("{BEND_SOURCE}{definition}"), &budget, &limits);
        assert_eq!(report.lowered_digest, Some(expected.recipe().digest().unwrap()), "{:?}", report.diagnostics);
    }
    let formatted = roundtrip(expected.recipe());
    assert!(formatted.contains("kind: bend_centered"), "{formatted}");
    assert!(!formatted.contains("anchor:"), "{formatted}");
}

#[test]
fn invalid_bend_anchors_point_to_the_authored_value() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    for (kind, anchor, fields, message) in [
        (
            "bend",
            "middle",
            "bend_axis: z, angle: 90deg",
            "must be `start` or `center`",
        ),
        (
            "bend",
            "null",
            "bend_axis: z, angle: 90deg",
            "must be `start` or `center`",
        ),
        (
            "bend_centered",
            "start",
            "bend_axis: z, angle: 90deg",
            "requires `anchor: center`",
        ),
        (
            "twist",
            "center",
            "angle: 90deg",
            "`anchor` is only allowed with",
        ),
        (
            "taper",
            "start",
            "scale_start: [1, 1], scale_end: [0.5, 0.5]",
            "`anchor` is only allowed with",
        ),
    ] {
        let keywords = fields.replace(": ", " = ");
        for definition in [
            format!(
                "bent = deform {{ source: body, kind: {kind}, anchor: {anchor}, axis: x, {fields} }}"
            ),
            format!("bent = body | deform(kind = {kind}, anchor = {anchor}, axis = x, {keywords})"),
            format!(
                "bent = deform {{ source: body, deform: {kind} {{ anchor: {anchor}, axis: x, {fields} }} }}"
            ),
        ] {
            let source = format!("{BEND_SOURCE}{definition}");
            let error = parse_recipe_bzi(&source, &budget, &limits, &TemplateBudget::default())
                .unwrap_err();
            assert_eq!(error.code(), Some("bzi.invalid_deform_anchor"), "{error}");
            assert!(error.error.message.contains(message), "{error}");
            let span = error.span.unwrap();
            assert_eq!(&source[span.start..span.end], anchor);

            let report = check_bend_source(&source, &budget, &limits);
            let diagnostic = report
                .diagnostics
                .iter()
                .find(|item| item.code == "bzi.invalid_deform_anchor");
            assert_eq!(
                diagnostic.map(|item| item.span),
                Some(Some(span)),
                "{:?}",
                report.diagnostics
            );
        }
    }
}

fn check_bend_source(
    source: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> baozi_model::recipe::text::TextCheckReport {
    check_recipe_bzi(
        source,
        &BTreeMap::new(),
        budget,
        limits,
        &TemplateBudget::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

#[test]
fn roundtrips_every_node_operation() {
    let json = br#"{
        "schema_version": 1,
        "defs": {
            "box": {"op":"box","size":[1,2,3]},
            "chamfer": {"op":"chamfered_box","size":[1,2,3],"chamfer":0.2},
            "cylinder": {"op":"cylinder","radius_bottom":1,"radius_top":0.8,"height":2,"segments":16},
            "cone": {"op":"cone","radius":0.8,"height":2,"segments":16},
            "sphere": {"op":"sphere","radius":1,"segments_u":16,"segments_v":8},
            "capsule": {"op":"capsule","radius":1,"cylinder_height":2,"segments_u":16,"segments_v":8},
            "torus": {"op":"torus","major_radius":2,"minor_radius":0.5,"major_segments":16,"minor_segments":8},
            "extrude": {"op":"extrude","profile":{"outer":[[0,0],[1,0],[0,1]],"holes":[[[0.1,0.1],[0.1,0.2],[0.2,0.1]]]},"height":2,"top_chamfer":0.1},
            "revolve": {"op":"revolve","points_rz":[[0,0],[1,0],[0,1]],"segments":16},
            "sweep": {"op":"sweep","profile":{"outer":[[0,0],[1,0],[0,1]]},"path":{"points":[[0,0,0],[0,1,0]],"up_hint":[1,0,0],"twist_deg":10},"scale_end":0.8},
            "loft": {"op":"loft","sections":[{"profile":{"outer":[[0,0],[1,0],[0,1]]}},{"profile":{"outer":[[0,0],[1,0],[0,1]]},"transform":{"translate":[0,0,1]},"seam_index":0}],"resample_segments":8},
            "shell": {"op":"shell","source":"box","thickness":0.1,"direction":"centered","open_faces":{"facing":{"dir":[0,1,0],"angle_tol_deg":5}},"assertion":"non_empty"},
            "inset": {"op":"inset_faces","source":"box","selector":{"from_part":"box"},"distance":0.1},
            "face_extrude": {"op":"extrude_faces","source":"box","selector":"top","distance":0.2,"scale":0.75,"individual":true},
            "deform": {"op":"deform","source":"box","deform":{"kind":"bend","axis":"z","bend_axis":"x","angle_deg":45},"segments":8},
            "bevel": {"op":"bevel_edges","source":"box","selector":{"and":["convex",{"not":"concave"},{"or":[{"dihedral_angle_gt":30},{"face_tag":{"tag":"false","match_mode":"both"}}]}]},"width":0.01,"assertion":{"exact_count":4}},
            "subdivide": {"op":"subdivide","source":"box","levels":1,"scheme":"loop","creases":[{"selector":"all","weight":1,"assertion":"non_empty"}],"smooth_normals":false},
            "transform": {"op":"transform","source":"box","transform":{"translate":[0,1,2],"rotate_deg":[90,0,0],"scale":[1,2,3]}},
            "aligned": {"op":"align","source":"box","target":"sphere","y":{"source":"min","target":"max","offset":0.1}},
            "mirror": {"op":"mirror","source":"box","axis":"z"},
            "paint": {"op":"paint_material","source":"box","selector":{"and":["all",{"tag":"false"},{"or":[{"material":1},{"area_gt":1},{"not":{"in_box":{"min":[0,0,0],"max":[1,1,1]}}}]}]},"material":"null"},
            "tag": {"op":"tag_faces","source":"box","selector":"all","tag":"false"},
            "linear": {"op":"array_linear","source":"box","count":3,"step":[1,0,0]},
            "radial": {"op":"array_radial","source":"box","count":3,"axis":[0,1,0],"angle_deg":360},
            "sockets": {"op":"define_sockets","source":"box","sockets":[{"name":"top_center","origin":[0,0,0],"up":[0,1,0],"forward":[0,0,1]}]},
            "boolean": {"op":"boolean","left":"box","right":"box","operation":"union","engine":"exact"},
            "group": {"op":"group","children":[{"source":"sockets","name":"group_first","children":[{"source":"box","attach":{"kind":"socket","parent_socket":{"named":"top_center"},"child_socket":{"anchor":"bottom_center"},"gap":0.1}},{"source":"sphere","attach":{"kind":"on_top"}}]}]},
            "top": {"op":"place_on_top","target":"box","child":"sphere","gap":0.2,"target_name":"base","child_name":"moving"},
            "socket": {"op":"attach_socket","target":"sockets","target_socket":{"named":"top_center"},"child":"box","child_socket":{"anchor":"bottom_center"}},
            "external": {"op":"external_part","logical_ref":"mesh/{source}.glb"},
            "solid": {"op":"external_solid","logical_ref":"other.glb","node_filter":"false","material":"null"},
            "clean": {"op":"condition_external","source":"external","steps":[{"step":"remove_degenerates"},{"step":"weld_vertices"},{"step":"fix_infacing_normals"},{"step":"simplify","target_ratio":0.5,"max_error":0.1,"lock_boundaries":false},{"step":"simplify","target_triangles":10},{"step":"recompute_normals","smooth_angle_deg":45,"overwrite_existing":true,"recompute_tangents":true}]},
            "fit": {"op":"fit_bounds","source":"clean","fit_box_m":[1,2,3],"center_xz":false,"ground_y":true},
            "proxy": {"op":"collision_proxy","source":"fit","kind":"capsule","margin_m":0.01,"segments":8}
        },
        "materials":{"null":{}},
        "roots":[{"source":"group","name":"first","ground":true},{"source":"proxy","name":"last"}]
    }"#;
    let recipe = Recipe::from_json_bounded(json, &ModelBudget::default()).unwrap();
    assert_eq!(recipe.defs.len(), 34);
    let formatted = roundtrip(&recipe);
    assert!(formatted.contains("clean = condition_external {"));
    assert!(formatted.contains("material \"null\" {"));
    assert!(!formatted.contains(" | "));
}

#[test]
fn roundtrips_nested_assets_and_ordered_animations() {
    let json = br#"{
        "schema_version": 1,
        "defs": {
            "body":{"op":"box","size":[1,1,1]},
            "twist":{"op":"deform","source":"body","deform":{"kind":"twist","axis":"y","angle_deg":15}},
            "taper":{"op":"deform","source":"body","deform":{"kind":"taper","axis":"y","scale_start":[1,1],"scale_end":[0.5,0.75]}},
            "fit":{"op":"fit_bounds","source":"body","target_extent_m":1.5},
            "proxy":{"op":"collision_proxy","source":"fit"}
        },
        "textures": {
            "checker":{"kind":"checker","width":8,"height":8,"color_a":[0,0,0,1],"color_b":[1,1,1,1],"tiles":[2,2]},
            "stripes":{"kind":"stripes","width":8,"height":8,"color_a":[0,0,0,1],"color_b":[1,1,1,1],"count":2,"axis":"v"},
            "grid":{"kind":"grid","width":8,"height":8,"color_a":[0,0,0,1],"color_b":[1,1,1,1],"tiles":[2,2],"line_width":0.1},
            "gradient":{"kind":"gradient","width":8,"height":8,"color_a":[0,0,0,1],"color_b":[1,1,1,1]},
            "brushed":{"kind":"brushed_metal","width":8,"height":8,"color_a":[0,0,0,1],"color_b":[1,1,1,1],"streaks":2,"seed":18446744073709551615},
            "brick":{"kind":"brick","width":8,"height":8,"brick_color":[0.8,0.2,0,1],"mortar_color":[1,1,1,1],"tiles":[2,2],"mortar_width":0.1},
            "mr":{"kind":"metallic_roughness","width":8,"height":8,"occlusion":0.7,"roughness":0.25,"metallic":0.5},
            "sine":{"kind":"normal_map","width":8,"height":8,"height_source":{"kind":"sine","cycles":[1,2]}},
            "normal":{"kind":"normal_map","width":8,"height":8,"height_source":{"kind":"brushed_metal","streaks":2,"seed":1},"strength":0.75}
        },
        "materials": {
            "paint":{"base_color":[0.1,0.2,0.3,1],"clearcoat":0.4,"alpha_mode":{"mode":"mask","cutoff":0.3},"base_color_texture":{"texture":"brick","offset":[0.1,-0.2],"rotation_deg":-15,"scale":[2,4]},"normal_texture":{"texture":"normal"},"metallic_roughness_texture":{"texture":"mr"},"emissive_texture":{"texture":"checker"},"occlusion_texture":{"texture":"mr"}},
            "clear":{"alpha_mode":{"mode":"blend"},"transmission":0.2},
            "default":{"alpha_mode":{"mode":"opaque"}}
        },
        "skeletons":{"rig":{"joints":[{"name":"floor"},{"name":"trim","parent":"floor","transform":{"translate":[0,1,0]}}]}},
        "roots":[
            {"source":"body","name":"body","skin":{"skeleton":"rig","weights":{"kind":"rigid","joint":"floor"}}},
            {"source":"body","name":"gradient","skin":{"skeleton":"rig","weights":{"kind":"axis_gradient","axis":[0,1,0],"stops":[{"coord":0,"joint":"floor"},{"coord":1,"joint":"trim"}],"smoothstep":true}}},
            {"source":"body","name":"nearest","skin":{"skeleton":"rig","weights":{"kind":"bone_proximity","falloff":2,"max_influences":2}}},
            {"source":"body","name":"tags","skin":{"skeleton":"rig","weights":{"kind":"by_face_tag","rules":{"for":"trim","trim.{edge}":"trim"},"fallback_joint":"floor"}}}
        ],
        "animations":[
            {"target":"body","timestamps":[0,1],"values":{"translation":[[0,0,0],[0,1,0]]}},
            {"target":"body","clip":"scale","interpolation":"step","timestamps":[0,1],"values":{"scale":[[1,1,1],[2,2,2]]}},
            {"target":"body","clip":"quat","interpolation":"slerp","timestamps":[0,1],"values":{"rotation":[[0,0,0,1],[0,0,1,0]]}},
            {"target":"body","clip":"spin","timestamps":[0,1],"values":{"axis_angle_deg":{"axis":[0,1,0],"angles_deg":[0,450]}}},
            {"target":"body","clip":"euler","timestamps":[0,1],"values":{"euler_deg":{"order":"zyx","values":[[0,0,0],[90,180,270]]}}}
        ],
        "motions":[
            {"kind":"spin","target":"body","start_time":0,"duration":1,"axis":[0,1,0],"start_angle_deg":0,"angle_deg":360,"extrapolation":"repeat"},
            {"kind":"oscillate","target":"body","start_time":0,"duration":1,"channel":{"kind":"rotate","axis":[0,1,0]},"amplitude":90,"cycles":1,"phase_deg":0,"extrapolation":"ping_pong"},
            {"kind":"oscillate","target":"body","start_time":0,"duration":1,"channel":{"kind":"translate","axis":[0,1,0]},"amplitude":0.1,"cycles":1,"phase_deg":0},
            {"kind":"oscillate","target":"body","start_time":0,"duration":1,"channel":{"kind":"scale","axis":[0,1,0]},"amplitude":0.1,"cycles":1,"phase_deg":0},
            {"kind":"orbit","target":"body","start_time":0,"duration":1,"axis":[0,1,0],"center":[0,0,0],"angle_deg":360,"orient_to_tangent":true}
        ]
    }"#;
    let recipe = Recipe::from_json_bounded(json, &ModelBudget::default()).unwrap();
    let formatted = roundtrip(&recipe);
    assert!(formatted.contains("18446744073709551615"));
    assert!(formatted.contains("0.10000000149011612"));
}

#[test]
fn quotes_contextual_keywords_special_names_and_literal_braces() {
    let mut recipe = Recipe::default();
    let keywords_and_empty = [
        "true",
        "false",
        "null",
        "bzi",
        "name",
        "param",
        "params",
        "override",
        "material",
        "texture",
        "skeleton",
        "root",
        "roots",
        "animation",
        "motion",
        "for",
        "in",
        "",
    ];
    for name in
        keywords_and_empty
            .into_iter()
            .chain(["part.__pipe_0", "雪.{{name}}{\"}", "escaped\u{0}\n"])
    {
        recipe.defs.insert(
            name.to_owned(),
            NodeDef::ExternalPart {
                logical_ref: name.to_owned(),
            },
        );
    }
    let source = roundtrip(&recipe);
    for name in keywords_and_empty {
        assert!(source.contains(&format!("\n\"{name}\" = ")), "{source}");
        assert!(
            source.contains(&format!("logical_ref: \"{name}\"")),
            "{source}"
        );
    }
    assert!(source.contains("\"part.__pipe_0\" = external_part"));
    assert!(source.contains(r#""雪.{{{{name}}}}{{\"}}""#));
    assert!(source.contains(r#""escaped\u0000\n""#));
}

#[test]
fn template_keeps_markers_defaults_and_original_override_types() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let template = r#"{
        "schema_version": 1,
        "name":{"$param":"for"},
        "params":{
            "for":{"type":"string","default":"name","description":"Keep {braces}"},
            "neg":{"type":"float","default":1.0,"min":-2.0,"max":2.0},
            "seed":{"type":"uint","default":2},
            "legacy":{"type":"uint","default":0},
            "huge":{"type":"uint","default":0},
            "flag":{"type":"bool","default":false},
            "signed":{"type":"int","default":-1}
        },
        "defs":{"part":{"op":"box","size":[{"$expr":"  max( 1,\t legacy ) + signed  "},1,1]}},
        "roots":[{"source":"part","ground":{"$param":"flag"},"transform":{"translate":[{"$param":"neg"},0,0]}}]
    }"#;
    let overrides = BTreeMap::from([
        (
            "for".into(),
            ParamValue::String("雪{literal} \"text\"\n".into()),
        ),
        ("neg".into(), ParamValue::Float(-0.0)),
        ("seed".into(), ParamValue::Uint(1)),
        ("legacy".into(), ParamValue::Int(1)),
        ("huge".into(), ParamValue::Uint(u64::MAX)),
        ("flag".into(), ParamValue::Bool(true)),
        ("signed".into(), ParamValue::Int(-2)),
    ]);
    let source = format_template_bzi(template, &overrides, &budget, &limits).unwrap();
    for statement in [
        "override seed = uint(1)",
        "override legacy = int(1)",
        "override neg = float(-0.0)",
        "override huge = uint(18446744073709551615)",
        "override flag = true",
        "override signed = int(-2)",
        r#"override "for" = "雪{{literal}} \"text\"\n""#,
    ] {
        assert!(source.contains(statement), "{source}");
    }
    let parsed = parse(&source, &budget, &limits);
    assert!(parsed.resolved.had_template_markers);
    assert_eq!(parsed.param_overrides, overrides);
    let ParamValue::Float(zero) = parsed.param_overrides["neg"] else {
        panic!("expected float override");
    };
    assert_eq!(zero.to_bits(), (-0.0_f64).to_bits());
    let original: Value = serde_json::from_str(template).unwrap();
    let lowered: Value = serde_json::from_str(&parsed.template_json).unwrap();
    for key in ["params", "name", "defs", "roots"] {
        assert_eq!(lowered[key], original[key], "{key}");
    }
    let resolved = Recipe::from_json_with_params(template.as_bytes(), &overrides, &budget).unwrap();
    assert_identity(&resolved.recipe, &parsed.resolved.recipe);
    assert_eq!(
        source,
        format_template_bzi(
            &parsed.template_json,
            &parsed.param_overrides,
            &budget,
            &limits,
        )
        .unwrap()
    );
}

#[test]
fn explicit_empty_params_still_attaches_a_template() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let formatted = format_template_bzi(
        r#"{"schema_version":1,"params":{}}"#,
        &BTreeMap::new(),
        &budget,
        &limits,
    )
    .unwrap();
    assert!(formatted.contains("params {}"));
    assert!(
        parse(&formatted, &budget, &limits)
            .resolved
            .had_template_markers
    );
}

#[test]
fn roundtrips_m5_252_level_selector_on_the_test_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(check_m5_deep_selector)
        .unwrap()
        .join()
        .unwrap();
}

fn check_m5_deep_selector() {
    let selector = (0..252).fold(EdgeSelector::All, |inner, _| {
        EdgeSelector::Not(Box::new(inner))
    });
    let recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .define(
            "bevel",
            NodeDef::BevelEdges {
                source: "box".into(),
                selector,
                width: 0.1,
                segments: 1,
                assertion: SelectorAssertion::None,
            },
        )
        .build()
        .unwrap();
    let source = roundtrip(&recipe);
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let reformatted = format_source_bzi(&source, &budget, &limits).unwrap();
    let digest = recipe.digest().unwrap();
    for input in [&source, &reformatted] {
        let report = check_recipe_bzi(
            input,
            &BTreeMap::new(),
            &budget,
            &limits,
            &TemplateBudget::default(),
            CsgControl::default(),
            &NullResolver,
        );
        assert_eq!(
            report.lowered_digest.as_ref(),
            Some(&digest),
            "{:?}",
            report.diagnostics
        );
    }
    let json = recipe.to_canonical_json().unwrap();
    let template = format!("{},\"params\":{{}}}}", json.strip_suffix('}').unwrap());
    let formatted = format_template_bzi(&template, &BTreeMap::new(), &budget, &limits).unwrap();
    let parsed = parse(&formatted, &budget, &limits);
    assert_identity(&recipe, &parsed.resolved.recipe);
    assert!(parsed.resolved.had_template_markers);
}

#[test]
fn enforces_independent_output_token_depth_and_memory_limits() {
    let recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .build()
        .unwrap();
    let budget = ModelBudget::default();
    let mut limits = TextParseBudget::for_model(&budget);
    let len = format_recipe_bzi(&recipe, &budget, &limits).unwrap().len();
    let adjustments: [fn(&mut TextParseBudget, usize); 4] = [
        |limits: &mut TextParseBudget, len| limits.max_formatted_bytes = len - 1,
        |limits: &mut TextParseBudget, len| limits.max_source_bytes = len - 1,
        |limits: &mut TextParseBudget, _| limits.max_tokens = 3,
        |limits: &mut TextParseBudget, _| limits.max_nesting_depth = 1,
    ];
    for adjust in adjustments {
        adjust(&mut limits, len);
        assert_eq!(
            format_recipe_bzi(&recipe, &budget, &limits)
                .unwrap_err()
                .kind,
            ModelErrorKind::BudgetExceeded
        );
        limits = TextParseBudget::for_model(&budget);
    }
    limits.max_formatted_bytes = len;
    limits.max_source_bytes = len;
    assert_eq!(
        format_recipe_bzi(&recipe, &budget, &limits).unwrap().len(),
        len
    );
    let short_memory = budget.with_max_memory_bytes(len - 1);
    assert_eq!(
        format_recipe_bzi(&recipe, &short_memory, &limits)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn token_budget_counts_negative_override_and_record_punctuation() {
    let template = r#"{"schema_version":1,"params":{"f":{"type":"float","default":0.0}}}"#;
    let overrides = BTreeMap::from([("f".to_owned(), ParamValue::Float(-0.0))]);
    let budget = ModelBudget::default();
    let mut limits = TextParseBudget::for_model(&budget);
    limits.max_tokens = 26;
    let source = format_template_bzi(template, &overrides, &budget, &limits).unwrap();
    assert_eq!(parse(&source, &budget, &limits).param_overrides, overrides);
    limits.max_tokens -= 1;
    assert_eq!(
        format_template_bzi(template, &overrides, &budget, &limits)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn applies_lowered_and_resolved_json_caps_independently() {
    let budget = ModelBudget::default();
    let mut limits = TextParseBudget::for_model(&budget);
    let text = "x".repeat(512);
    let template = format!(
        r#"{{"schema_version":1,"params":{{"label":{{"type":"string","default":"{text}"}}}},
        "name":{{"$param":"label"}},"defs":{{"leaf":{{"op":"external_part","logical_ref":{{"$param":"label"}}}}}}}}"#
    );
    let overrides = BTreeMap::new();
    let formatted = format_template_bzi(&template, &overrides, &budget, &limits).unwrap();
    let lowered_len = parse(&formatted, &budget, &limits).template_json.len();
    limits.max_lowered_json_bytes = lowered_len - 1;
    assert_eq!(
        format_template_bzi(&template, &overrides, &budget, &limits)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    limits.max_lowered_json_bytes = lowered_len;
    assert_eq!(
        format_template_bzi(&template, &overrides, &budget, &limits).unwrap(),
        formatted
    );
    limits.max_resolved_json_bytes = lowered_len;
    assert_eq!(
        format_template_bzi(&template, &overrides, &budget, &limits)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn counts_lowered_json_before_reserving_formatted_output() {
    // BZI quotes literal braces by doubling them. Leave headroom for the input
    // and decoded document, with insufficient memory for the larger BZI output.
    let name = "{".repeat(2048);
    let template = format!(r#"{{"schema_version":1,"name":"{name}"}}"#);
    let budget = ModelBudget::default().with_max_memory_bytes(2 * template.len() + 512);
    let mut limits = TextParseBudget::for_model(&budget);
    let overrides = BTreeMap::new();
    let error = format_template_bzi(&template, &overrides, &budget, &limits).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("memory bytes"), "{error}");

    limits.max_lowered_json_bytes = template.len() - 1;
    let error = format_template_bzi(&template, &overrides, &budget, &limits).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("lowered JSON bytes"), "{error}");
}

#[test]
fn template_fields_and_defaults_preserve_float_zero_signs() {
    let template = r#"{
        "schema_version":1,
        "params":{"offset":{"type":"float","default":-0.0}},
        "defs":{"part":{"op":"box","size":[1,1,1]}},
        "roots":[{"source":"part","transform":{"translate":[-0.0,{"$param":"offset"},0.0]}}]
    }"#;
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let text = format_template_bzi(template, &BTreeMap::new(), &budget, &limits).unwrap();
    let parsed = parse(&text, &budget, &limits);
    let lowered: Value = serde_json::from_str(&parsed.template_json).unwrap();
    let literal = &lowered["roots"][0]["transform"]["translate"][0];
    let default = &lowered["params"]["offset"]["default"];
    for zero in [literal, default] {
        assert_eq!(zero.as_f64().unwrap().to_bits(), (-0.0_f64).to_bits());
    }
    assert_eq!(
        parsed.recipe().roots[0]
            .transform
            .translate
            .map(f64::to_bits),
        [0; 3]
    );
}

#[test]
fn does_not_double_bill_recipe_stage_bytes_or_nodes() {
    let mut recipe = RecipeBuilder::new()
        .box_part("leaf", [1.0; 3])
        .build()
        .unwrap();
    recipe.name = Some("x".repeat(2048));
    let mut budget = ModelBudget::default();
    budget.max_recipe_bytes = recipe.to_canonical_json().unwrap().len();
    budget.max_nodes = recipe.defs.len() + recipe.roots.len();
    let limits = TextParseBudget::for_model(&budget);
    let source = format_recipe_bzi(&recipe, &budget, &limits).unwrap();
    assert_identity(&recipe, &parse(&source, &budget, &limits).resolved.recipe);
}

#[test]
fn borrowed_template_bytes_stay_charged_during_readback() {
    let template = r#"{"schema_version":1,"params":{},"name":"seed"}"#;
    let padded = format!("{}{template}", " ".repeat(8192));
    let budget = ModelBudget::default().with_max_memory_bytes(padded.len() + 512);
    let limits = TextParseBudget::for_model(&budget);
    let overrides = BTreeMap::new();
    format_template_bzi(template, &overrides, &budget, &limits).unwrap();
    let error = format_template_bzi(&padded, &overrides, &budget, &limits).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("memory"), "{error}");
}

#[test]
fn hard_json_depth_cannot_be_raised_for_formatting() {
    let budget = ModelBudget::default();
    let mut limits = TextParseBudget::for_model(&budget);
    limits.max_nesting_depth = usize::MAX;
    let mut template = String::from(
        r#"{"schema_version":1,"defs":{"bevel":{"op":"bevel_edges","source":"box","width":0.1,"selector":"#,
    );
    template.push_str(&r#"{"not":"#.repeat(260));
    template.push_str(r#""all""#);
    template.push_str(&"}".repeat(263));
    assert_eq!(
        format_template_bzi(&template, &BTreeMap::new(), &budget, &limits)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}
