use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::text::{
    NullResolver, TextCheckReport, TextError, TextParseBudget, check_recipe_bzi, format_recipe_bzi,
    format_source_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{NodeDef, PathSpec, TemplateBudget, compute_build_key};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, Recipe, compile_recipe};

fn parse(source: &str) -> Result<Recipe, TextError> {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .map(|parsed| parsed.resolved.recipe)
}

fn check(source: &str) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &BTreeMap::new(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

fn round_trip(source: &str) -> Recipe {
    let recipe = parse(source).unwrap();
    let json = recipe.to_canonical_json().unwrap();
    let digest = recipe.digest().unwrap();
    let budget = ModelBudget::default();
    let text_budget = TextParseBudget::default();
    let decoded = Recipe::from_json_bounded(json.as_bytes(), &budget).unwrap();
    let canonical = format_recipe_bzi(&decoded, &budget, &text_budget).unwrap();
    let formatted = format_source_bzi(source, &budget, &text_budget).unwrap();
    for text in [&canonical, &formatted] {
        assert_eq!(parse(text).unwrap().to_canonical_json().unwrap(), json);
    }
    for text in [source, &canonical, &formatted] {
        let report = check(text);
        assert_eq!(
            report.lowered_digest.as_deref(),
            Some(digest.as_str()),
            "{report:?}"
        );
    }
    recipe
}

#[test]
fn scoped_path_calls_and_tags_round_trip_through_canonical_json() {
    let recipe = round_trip(
        r#"bzi 1
let cross_section: profile = profile {outer: [[-5mm,-5mm], [5mm,-5mm], [5mm,5mm], [-5mm,5mm]]}
curved = sweep {
    profile: cross_section,
    path: arc_path([0,0,0], 50mm, [0,1,0], [1,0,0], 90deg, 8, null, 0deg),
    profile_scale_curve: [[0,1], [0.5,2], [1,1]]
}
bezier = sweep {
    profile: cross_section,
    path: cubic_bezier([0,0,0], [0,50mm,0], [0,100mm,10mm], [0,150mm,10mm], 8)
}
spline = sweep {
    profile: cross_section,
    path: catmull_rom([[0,0,0], [0,50mm,0], [0,100mm,10mm]], false, 4)
}
record_arc = sweep {
    profile: cross_section,
    path: arc_path {center: [0,0,0], radius: 50mm, normal: [0,1,0], start_dir: [1,0,0], angle_deg: 90deg, segments: 8}
}
root {source: curved}
root {source: bezier}
root {source: spline}
"#,
    );
    assert!(matches!(
        recipe.defs["curved"],
        NodeDef::Sweep {
            path: PathSpec::Arc { segments: 8, .. },
            profile_scale_curve: Some(_),
            ..
        }
    ));
    assert!(matches!(
        recipe.defs["bezier"],
        NodeDef::Sweep {
            path: PathSpec::CubicBezier { segments: 8, .. },
            ..
        }
    ));
    assert!(matches!(
        recipe.defs["spline"],
        NodeDef::Sweep {
            path: PathSpec::CatmullRom {
                segments_per_span: 4,
                ..
            },
            ..
        }
    ));
    assert_eq!(compile(&recipe).scene.meshes.len(), 3);
}

#[test]
fn authored_callables_win_in_general_and_path_slots() {
    let recipe = round_trip(
        r#"bzi 1
fn arc_path() -> uint { 8 }
fn catmull_rom() -> uint { 12 }
fn cubic_bezier() -> path { path {points: [[0,0,0], [0,50mm,0]]} }
shaft = cylinder(10mm, 50mm, arc_path())
lip = cylinder(12mm, 5mm, catmull_rom())
tube = sweep {
    profile: profile {outer: [[0,0], [2mm,0], [2mm,2mm], [0,2mm]]},
    path: cubic_bezier()
}
"#,
    );
    assert!(matches!(
        recipe.defs["shaft"],
        NodeDef::Cylinder { segments: 8, .. }
    ));
    assert!(matches!(
        recipe.defs["lip"],
        NodeDef::Cylinder { segments: 12, .. }
    ));
    assert!(matches!(
        recipe.defs["tube"],
        NodeDef::Sweep {
            path: PathSpec::Polyline(_),
            ..
        }
    ));

    let source = "bzi 1\nlet valid = arc_path([0,0,0], 50mm, [0,1,0], [1,0,0], 90deg, 8)\n";
    assert!(check(source).lowered_digest.is_some());
    let bad = "bzi 1\nlet invalid = arc_path([0,0,0], 50mm)\n";
    assert!(check(bad).lowered_digest.is_none());
}

#[test]
fn surface_operators_accept_pipe_and_positional_forms() {
    let recipe = round_trip(
        r#"bzi 1
body = box(100mm, 100mm, 100mm)
atlas = auto_uv(body, 45deg, 64, 2)
piped_atlas = body | auto_uv(45deg, 64, 2)
baked = atlas | bake_surface_maps(64, 2)
plain_bake = bake_surface_maps(piped_atlas, 64, 2)
labelled = baked | project_decal(
    all,
    planar {origin: [0,0,50mm], u_axis: [1,0,0], v_axis: [0,1,0], width_m: 70mm, height_m: 70mm, max_depth_m: 1mm, front_facing_only: true},
    text {text: "90°×2", color: [0.3,0,1,1], stroke_width: 0.05},
    64, 2
)
root {source: labelled}
"#,
    );
    let defs = serde_json::to_value(&recipe.defs).unwrap();
    assert_eq!(defs["atlas"], defs["piped_atlas"]);
    assert_eq!(defs["baked"]["source"], "atlas");
    assert_eq!(defs["plain_bake"]["source"], "piped_atlas");
    assert_eq!(defs["labelled"]["pattern"]["text"], "90°×2");
    let model = compile(&recipe);
    assert_eq!(model.scene.images.len(), 2);

    let options = format!(
        "CompileOptions {{ default_engine: Auto, validate_f32_export_precision: false, smooth_angle_deg: 45.0, check_coarse_overlap: false }};csg={}",
        baozi_model::has_csg_backend()
    );
    let untagged = compute_build_key(&model.recipe_digest, &BTreeMap::new(), &options);
    assert_ne!(model.build_key, untagged);
    let only_uv =
        parse("bzi 1\nbody = box(1m, 1m, 1m) | auto_uv(45deg, 64, 2)\nroot {source: body}\n")
            .unwrap();
    let model = compile(&only_uv);
    assert_ne!(
        model.build_key,
        compute_build_key(&model.recipe_digest, &BTreeMap::new(), &options)
    );
}

fn compile(recipe: &Recipe) -> CompiledModel {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
}
