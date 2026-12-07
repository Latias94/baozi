use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextError, TextParseBudget, check_recipe_bzi, format_recipe_bzi,
    format_source_bzi, parse_recipe_bzi,
};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, ModelErrorKind};
use serde_json::{Value, json};

fn parse(source: &str, budget: &ModelBudget) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
}

fn compile(source: &str) -> CompiledModel {
    let budget = ModelBudget::default();
    let model = parse(source, &budget)
        .unwrap()
        .compile(
            source,
            &budget,
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
    model.scene.validate().unwrap();
    model
}

fn check_roundtrip(source: &str) -> (String, Value) {
    let budget = ModelBudget::default();
    let text = TextParseBudget::default();
    let source_formatted = format_source_bzi(source, &budget, &text).unwrap();
    assert_eq!(
        format_source_bzi(&source_formatted, &budget, &text).unwrap(),
        source_formatted
    );
    let parsed = parse(source, &budget).unwrap();
    let recipe = parsed.recipe();
    let canonical = format_recipe_bzi(recipe, &budget, &text).unwrap();
    let digest = recipe.digest().unwrap();
    for input in [source, &source_formatted, &canonical] {
        let report = check_recipe_bzi(
            input,
            &BTreeMap::new(),
            &budget,
            &text,
            &TemplateBudget::default(),
            CsgControl::default(),
            &NullResolver,
        );
        assert_eq!(
            report.lowered_digest.as_deref(),
            Some(digest.as_str()),
            "{:#?}",
            report.diagnostics
        );
    }
    let reparsed = parse(&canonical, &budget).unwrap();
    assert_eq!(
        format_recipe_bzi(reparsed.recipe(), &budget, &text).unwrap(),
        canonical
    );
    (source_formatted, serde_json::to_value(recipe).unwrap())
}

#[test]
fn selectors_flatten_precedence_and_keep_shape_pipes() {
    let source = r#"bzi 1
material panel { base_color: [0.1, 0.2, 0.3, 1] }
a = box(40mm, 20mm, 30mm)
b = box(10mm, 5mm, 40mm) | translate(0, 7.5mm, 0)
beveled = a | bevel_edges(convex&!tag("port")&&on_seam("a", "b"),width=1mm,segments=2)
painted = a | paint((top||bottom)&!tag("keep"), panel) | translate(0, 30mm, 0)
mixed = a | tag_faces { selector: top|bottom||facing([0, 1, 0], 15deg)&from_part("a"), tag: "mixed" }
aliases = a | bevel_edges(selector = boolean_seam_between("a", "b"), width = 1mm)
root { source: beveled }
root { source: painted }
root { source: mixed }
root { source: aliases }
"#;
    let (formatted, recipe) = check_roundtrip(source);
    let defs = &recipe["defs"];
    assert!(formatted.contains("convex & !tag(\"port\") &&"));
    assert!(formatted.contains("width = 1mm"));
    assert_eq!(
        defs["beveled"]["selector"],
        json!({"and":["convex", {"not":{"face_tag":{"tag":"port", "match_mode":"any"}}},
            {"on_seam":{"a":"a", "b":"b"}}]})
    );
    assert_eq!(
        defs["painted.__pipe_1"]["selector"],
        json!({"and":[{"or":["top", "bottom"]}, {"not":{"tag":"keep"}}]})
    );
    assert_eq!(
        defs["mixed"]["selector"],
        json!({"or":["top", "bottom", {"and":[{"facing":{"dir":[0.0, 1.0, 0.0],
            "angle_tol_deg":15.0}}, {"from_part":"a"}]}]})
    );
    assert_eq!(
        defs["aliases"]["selector"],
        json!({"on_seam":{"a":"a", "b":"b"}})
    );
    compile(source);
    if cfg!(feature = "csg") {
        compile(&source.replace("beveled = a |", "cut = difference(a, b)\nbeveled = cut |"));
    }
}

#[test]
fn keyword_calls_mix_with_positional_arguments_and_pipe_inputs() {
    let source = r#"bzi 1
material black { base_color: [0, 0, 0, 1] }
let p = profile { outer: [[0, 0], [12mm, 0], [12mm, 8mm], [0, 8mm]] }
c = cylinder(r=6mm, h=20mm)
tapered = cylinder(radius_bottom=6mm, radius_top=4mm, height=20mm)
plate = extrude(p, 12mm, top_chamfer=1mm, bottom_chamfer=0.5mm)
body = box(30mm, 20mm, 10mm) | shell(thickness=2mm, open_faces=top)
pos = body | paint(bottom, "black")
named = body | paint(material="black", selector=bottom)
root { source: c }
root { source: tapered }
root { source: plate }
root { source: pos }
root { source: named }
"#;
    let (formatted, recipe) = check_roundtrip(source);
    assert!(formatted.contains("cylinder(r = 6mm, h = 20mm)"));
    let defs = &recipe["defs"];
    assert_eq!(defs["c"]["radius_bottom"], json!(0.006));
    assert_eq!(defs["c"]["radius_top"], json!(0.006));
    assert_eq!(defs["tapered"]["radius_top"], json!(0.004));
    assert_eq!(defs["plate"]["top_chamfer"], json!(0.001));
    assert_eq!(defs["plate"]["bottom_chamfer"], json!(0.0005));
    assert_eq!(defs["body"]["open_faces"], json!("top"));
    assert_eq!(defs["pos"], defs["named"]);
    compile(source);
}

#[test]
fn unit_free_aliases_use_canonical_slots_and_units() {
    let source = r#"bzi 1
body = box(40mm, 20mm, 30mm)
rotated = body | transform(rotate = [0deg, 45deg, 0deg])
radial = body | array_radial(count = 2, axis = [0, 1, 0], angle = 90deg)
proxy = body | collision_proxy(kind = box, margin = 0.5mm)
mapped = body | auto_uv(angle_threshold = 25deg)
twisted = deform { source: body, kind: twist, axis: y, angle: 15deg }
bent = deform { source: body, deform: bend { axis: y, bend_axis: x, angle: 10deg } }
decal = body | project_decal {
    face_selector: facing { dir: [0, 1, 0], angle_tol: 5deg },
    projection: planar {
        origin: [0, 10mm, 0], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
        width: 40mm, height: 12mm, max_depth: 2mm, front_facing_only: true,
    },
    pattern: caution_stripes(color_a = [1,0,0,1], color_b = [0,0,0,1], count = 4, angle = 30deg),
}
baked = body | bake_surface_maps(cavity_ao = cavity_ao {
    ao_darkening: 0.2, ao_roughness_boost: 0.1, ray_samples: 4, max_distance: 3mm,
})
node { source: body, name: "grams", rotate: [0deg, 45deg, 0deg], rigid_body: { kind: dynamic, mass: 250g } }
root { source: body, name: "kilograms", rigid_body: rigid_body(kind = dynamic, mass = 0.5kg) }
"#;
    let (_, recipe) = check_roundtrip(source);
    let defs = &recipe["defs"];
    let roots = &recipe["roots"];
    assert_eq!(roots[0]["rigid_body"]["mass_kg"], json!(0.25));
    assert_eq!(roots[1]["rigid_body"]["mass_kg"], json!(0.5));
    assert_eq!(roots[0]["transform"]["rotate_deg"], json!([0.0, 45.0, 0.0]));
    assert_eq!(defs["rotated"]["transform"], roots[0]["transform"]);
    assert_eq!(defs["radial"]["angle_deg"], json!(90.0));
    assert_eq!(defs["proxy"]["margin_m"], json!(0.0005));
    assert_eq!(defs["mapped"]["angle_threshold_deg"], json!(25.0));
    assert_eq!(defs["twisted"]["deform"]["angle_deg"], json!(15.0));
    assert_eq!(defs["bent"]["deform"]["angle_deg"], json!(10.0));
    assert_eq!(defs["decal"]["projection"]["width_m"], json!(0.04));
    assert_eq!(defs["decal"]["projection"]["height_m"], json!(0.012));
    assert_eq!(defs["decal"]["projection"]["max_depth_m"], json!(0.002));
    assert_eq!(defs["decal"]["pattern"]["angle_deg"], json!(30.0));
    assert_eq!(
        defs["decal"]["face_selector"]["facing"]["angle_tol_deg"],
        json!(5.0)
    );
    assert_eq!(defs["baked"]["cavity_ao"]["max_distance_m"], json!(0.003));
}

#[test]
fn aliases_and_keyword_arguments_report_conflicts() {
    let budget = ModelBudget::default();
    for (statement, message) in [
        (
            "result = body | array_radial {count: 2, axis: [0,1,0], angle: 40deg, angle_deg: 45deg}",
            "angle_deg",
        ),
        (
            "result = body | auto_uv(angle_threshold = 40deg, angle_threshold_deg = 45deg)",
            "angle_threshold_deg",
        ),
        (
            "result = cylinder(r = 6mm, radius_top = 4mm, h = 20mm)",
            "radius_top",
        ),
        (
            "result = body | shell(source = body, thickness = 2mm)",
            "pipe",
        ),
        (
            "result = body | bevel_edges(convex, 1mm, width = 2mm)",
            "width",
        ),
        (
            "result = body | bevel_edges(width = 1mm, convex)",
            "positional",
        ),
        ("result = body | shell(thickness = 2g)", "mass field"),
    ] {
        let source = format!("bzi 1\nbody = box(30mm, 20mm, 10mm)\n{statement}");
        let error = parse(&source, &budget).unwrap_err();
        let detail = format!("{error:?}");
        assert!(detail.contains(message), "{statement}\n{detail}");
        if matches!(
            message,
            "angle_deg" | "angle_threshold_deg" | "radius_top" | "width"
        ) {
            assert!(detail.contains("duplicate"), "{detail}");
        }
    }
}

const CURVES: &str = r#"
c = cylinder(10mm, 30mm)
s = sphere(15mm)
frustum = cylinder(5mm, 10mm, height = 20mm)
record = cylinder { radius_bottom: 5mm, radius_top: 10mm, height: 20mm }
cone_shape = cone(r = 10mm, h = 12mm)
capsule_shape = capsule(r = 10mm, h = 15mm)
donut = torus(10mm, 3mm, minor_segments = 15)
turned = revolve([[0, 0], [10mm, 0], [10mm, 20mm], [0, 20mm]])
explicit = cylinder(10mm, 30mm, 13)
root { source: c }
root { source: s }
root { source: frustum }
root { source: record }
root { source: cone_shape }
root { source: capsule_shape }
root { source: donut }
root { source: turned }
root { source: explicit }
"#;

#[test]
fn chord_tolerance_derives_axis_aligned_subdivisions() {
    let fine = format!("bzi 1\noption chord_tol=0.02mm\n{CURVES}");
    let coarse = format!("bzi 1\noption chord_tol = 0.1mm\n{CURVES}");
    let default = format!("bzi 1\n{CURVES}");
    let (formatted, fine_recipe) = check_roundtrip(&fine);
    assert!(formatted.contains("option chord_tol = 0.02mm\n"));
    let (_, coarse_recipe) = check_roundtrip(&coarse);
    let (_, default_recipe) = check_roundtrip(&default);
    for (recipe, cylinder, sphere) in [
        (fine_recipe, 52, 64),
        (coarse_recipe, 24, 28),
        (default_recipe, 32, 40),
    ] {
        let defs = &recipe["defs"];
        assert_eq!(defs["c"]["segments"], json!(cylinder));
        assert_eq!(defs["s"]["segments_u"], json!(sphere));
        assert_eq!(defs["s"]["segments_v"], json!(sphere / 2));
        assert_eq!(defs["frustum"], defs["record"]);
        assert_eq!(defs["cone_shape"]["segments"], json!(cylinder));
        assert_eq!(defs["capsule_shape"]["segments_u"], json!(cylinder));
        assert_eq!(defs["turned"]["segments"], json!(cylinder));
        assert_eq!(defs["donut"]["minor_segments"], json!(15));
        assert_eq!(defs["explicit"]["segments"], json!(13));
    }
    let budget = ModelBudget {
        max_segments: 37,
        ..ModelBudget::default()
    };
    let capped = parse(&fine, &budget).unwrap();
    let prims = serde_json::to_value(&capped.recipe().defs).unwrap();
    assert_eq!(prims["c"]["segments"], json!(36));
    assert_eq!(prims["s"]["segments_u"], json!(36));
    assert_eq!(prims["s"]["segments_v"], json!(18));
    compile(&fine);
}

#[test]
fn chord_tolerance_rejects_invalid_values_and_impossible_budgets() {
    let budget = ModelBudget::default();
    for option in [
        "option chord_tol = 0mm",
        "option chord_tol = -1mm",
        "option chord_tol = 1e999m",
        "option chord_tol = 1deg",
        "option chord_tol = 1mm\noption chord_tol = 2mm",
    ] {
        assert!(
            parse(
                &format!("bzi 1\n{option}\nc = cylinder(10mm, 30mm)"),
                &budget
            )
            .is_err(),
            "{option}"
        );
    }
    let budget = ModelBudget {
        max_segments: 15,
        ..budget
    };
    let error = parse("bzi 1\nc = cylinder(10mm, 30mm)", &budget).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
    assert!(parse("bzi 1\nc = cylinder(10mm, 30mm, 12)", &budget).is_ok());
}

#[test]
fn nodes_match_legacy_root_and_place_including_group_children() {
    let source = r#"bzi 1
body = box(30mm, 20mm, 10mm)
lid = box(30mm, 5mm, 10mm)
node { name: "base", source: body, children: [node { name: "cap", source: lid, translate: [0, 20mm, 0] }] }
assembly = group { children: [node { source: lid, name: "group_cap" }] }
roots [node { source: assembly }]
"#;
    let legacy = source
        .replacen("node { name: \"base\"", "root { name: \"base\"", 1)
        .replace("node {", "place {");
    let (formatted, recipe) = check_roundtrip(source);
    assert!(formatted.contains("node {"));
    assert_eq!(recipe, check_roundtrip(&legacy).1);
    let model = compile(source);
    let legacy_model = compile(&legacy);
    assert_eq!(model.scene.roots, legacy_model.scene.roots);
    assert_eq!(model.scene.nodes.len(), legacy_model.scene.nodes.len());
    assert_eq!(
        model.scene.nodes[1].transform,
        legacy_model.scene.nodes[1].transform
    );
}
