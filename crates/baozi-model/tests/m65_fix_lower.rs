use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextParseBudget, check_recipe_bzi, format_source_bzi,
    parse_recipe_bzi, parse_recipe_bzi_with_params,
};
use baozi_model::recipe::{NodeDef, ParamValue, TemplateBudget};
use baozi_model::{CompileOptions, ModelBudget};

fn parse(source: &str, enabled: bool) -> ParsedBziRecipe {
    let budget = ModelBudget::default();
    parse_recipe_bzi_with_params(
        source,
        &BTreeMap::from([("enabled".into(), ParamValue::Bool(enabled))]),
        &budget,
        &TextParseBudget::for_model(&budget),
        &TemplateBudget::default(),
    )
    .unwrap_or_else(|error| panic!("{error}\n{source}"))
}

#[test]
fn parameter_default_call_sites_survive_formatting() {
    let source = r#"bzi 1
part measure ( ) -> float {
   local = box(1,1,1)
   1.0
}
param w: float     =      measure( )
solid = box($w,1,1)
root {source: solid}
"#;
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let templates = TemplateBudget::default();
    let digest = |source| {
        parse_recipe_bzi(source, &budget, &limits, &templates)
            .unwrap()
            .recipe()
            .digest()
            .unwrap()
    };
    let formatted = format_source_bzi(source, &budget, &limits).unwrap();
    assert_ne!(formatted, source);
    assert_eq!(digest(source), digest(&formatted));
}

#[test]
fn interpolated_local_def_has_priority_over_public_def() {
    let source = r#"bzi 1
param enabled: bool = true
plate_left = box(7,7,7)
part panel(side: string) -> shape {
    plate_{side} = box(2,2,2)
    plate_{side}
}
out = panel("left")
root {source: out}
"#;
    let parsed = parse(source, true);
    let NodeDef::Transform { source, .. } = &parsed.recipe().defs["out"] else {
        panic!("expected part result alias");
    };
    assert!(matches!(&parsed.recipe().defs[source], NodeDef::Box { size } if *size == [2.0; 3]));
}

#[test]
fn builtins_and_geometry_shortcuts_cannot_be_shadowed() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let templates = TemplateBudget::default();
    for name in [
        "max",
        "sin",
        "union",
        "difference",
        "intersect",
        "translate",
        "rotate",
        "rotate_x",
        "rotate_y",
        "rotate_z",
        "scale",
        "place_on_top",
        "attach_socket",
    ] {
        for declaration in [
            format!("fn {name}() -> float {{ 1.0 }}"),
            format!("part {name}() -> shape {{ box(1,1,1) }}"),
        ] {
            let source = format!("bzi 1\n{declaration}\n");
            let error = parse_recipe_bzi(&source, &budget, &limits, &templates).unwrap_err();
            assert!(error.span.is_some(), "{declaration}: {error}");
            let report = check_recipe_bzi(
                &source,
                &BTreeMap::new(),
                &budget,
                &limits,
                &templates,
                CsgControl::default(),
                &NullResolver,
            );
            assert!(report.lowered_digest.is_none(), "{declaration}");
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "bzi.reserved_callable")
            );
        }
    }
}

#[test]
fn top_level_let_cannot_shadow_same_scope_shape_def() {
    let source = "bzi 1\nparam enabled: bool = true\nbase = box(1,1,1)\nother = box(2,2,2)\nlet base = other\nroot {source: base}\n";
    let budget = ModelBudget::default();
    let error = parse_recipe_bzi_with_params(
        source,
        &BTreeMap::from([("enabled".into(), ParamValue::Bool(true))]),
        &budget,
        &TextParseBudget::for_model(&budget),
        &TemplateBudget::default(),
    )
    .unwrap_err();
    assert_eq!(error.code(), Some("bzi.duplicate_binding"));

    let scoped = "bzi 1\nparam enabled: bool = true\nbase = box(1,1,1)\nother = box(2,2,2)\nif enabled { let base = other\n root {source: base} }\nroot {source: base}\n";
    let parsed = parse(scoped, true);
    assert_eq!(parsed.recipe().roots[0].source.as_deref(), Some("other"));
    assert_eq!(parsed.recipe().roots[1].source.as_deref(), Some("base"));
}

#[test]
fn conditional_arrays_keep_their_statically_unified_element_type() {
    let source = r#"bzi 1
param enabled: bool = false
let xs = [0, if enabled { 1m }]
let width = xs[0] + 1m
let only_lengths = [if enabled { 2m }]
let all_lengths = [only_lengths, [3m]]
out = box(width, all_lengths[1][0], 1m)
"#;
    for enabled in [false, true] {
        let parsed = parse(source, enabled);
        assert!(
            matches!(&parsed.recipe().defs["out"], NodeDef::Box { size } if *size == [1.0, 3.0, 1.0])
        );
    }
}

#[test]
fn conditional_placement_values_lower_in_roots_and_children() {
    let source = r#"bzi 1
param enabled: bool = false
a = box(1,1,1)
b = box(2,2,2)
roots = [
    if enabled { {source:a} } else { {source:b} },
    {source:a, children: [if enabled { {source:b} } else if false { {source:b} } else { {source:a} }]}
]
"#;
    for (enabled, root, child) in [(false, "b", "a"), (true, "a", "b")] {
        let parsed = parse(source, enabled);
        let roots = &parsed.recipe().roots;
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].source.as_deref(), Some(root));
        assert_eq!(roots[1].children[0].source.as_deref(), Some(child));
    }
}

#[test]
fn long_legacy_named_pipe_retains_its_intermediate_name() {
    let name = "a".repeat(505);
    let source = format!("bzi 1\nparam enabled: bool = true\n{name} = box(1,1,1) | mirror(x)\n");
    let parsed = parse(&source, true);
    assert!(
        parsed
            .recipe()
            .defs
            .contains_key(&format!("{name}.__pipe_0"))
    );
}

#[test]
fn selectors_agree_on_compiled_face_hits_after_slot_remap() {
    let template = r#"bzi 1
param enabled: bool = false
param slot: uint = 1
material "雪" {base_color: [0,1,0,1]}
material "é" {base_color: [1,0,0,1]}
part ornament() -> shape {
    material coat {base_color: [0,0,1,1]}
    box(5mm, 5mm, 5mm) | paint(all, coat)
}
blank = box(10mm, 10mm, 10mm)
top = paint(blank, {facing: {dir: [0,1,0], angle_tol_deg: 1deg}}, "é")
selected = paint_material {source: top, selector: {material: SLOT}, material: "雪", assertion: {exact_count: 1}}
root {source: selected}
if enabled {
    extra = ornament()
    root {source: extra, transform: {translate: [20mm,0,0]}}
}
"#;
    for enabled in [false, true] {
        for selector in ["1", "$slot", "$(slot + 0)"] {
            let source = template.replace("SLOT", selector);
            let parsed = parse(&source, enabled);
            let model = parsed
                .compile(
                    &source,
                    &ModelBudget::default(),
                    &CompileOptions::default(),
                    &mut NoopAssetResolver,
                    CsgControl::default(),
                )
                .unwrap_or_else(|error| panic!("{selector}, enabled={enabled}: {error}"));
            let mesh = &model.scene[model.scene.mesh_instances[0].mesh];
            let mut painted = 0;
            for primitive in &mesh.primitives {
                let name = primitive
                    .material
                    .and_then(|id| model.scene[id].name.as_deref());
                assert_ne!(name, Some("é"));
                if name == Some("雪") {
                    painted += primitive.corner_count() / 3;
                }
            }
            assert_eq!(painted, 2, "{selector}, enabled={enabled}");
        }
    }
}
