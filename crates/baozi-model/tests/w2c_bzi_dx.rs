use std::collections::BTreeMap;

use baozi_core::CancellationToken;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextCheckReport, TextError, TextParseBudget, check_recipe_bzi,
    format_source_bzi, parse_recipe_bzi,
};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, ModelErrorKind};

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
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

fn assert_unused_loops(source: &str, expected: &[&str]) {
    let report = check(source);
    assert!(report.lowered_digest.is_some(), "{:#?}", report.diagnostics);
    let unused: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "bzi.unused_loop_var")
        .map(|diagnostic| {
            let span = diagnostic.span.unwrap();
            &source[span.start..span.end]
        })
        .collect();
    assert_eq!(unused, expected, "{:#?}", report.diagnostics);
}

#[test]
fn loop_indices_are_used_in_definition_names_strings_and_arithmetic() {
    let source = r#"bzi 1
for i in 0..4 { slot_{i} = box(2mm, 2mm, 2mm) }
for width in 0..1 { block = box((width + 1) * 2mm, 2mm, 2mm) }
roots [for i in 0..2 {
    if true { {source: block, name: "slot_\u007bi}"} }
}]
"#;
    assert_unused_loops(source, &[]);
    let parsed = parse(source).unwrap();
    assert!(parsed.recipe().defs.contains_key("slot_3"));
    assert_eq!(parsed.recipe().roots[1].name.as_deref(), Some("slot_1"));
}

#[test]
fn interpolation_is_visited_when_a_definition_has_the_same_template() {
    let source = r#"bzi 1
for i in 0..4 {
    let suffix = "{i}"
    slot_{suffix} = box(2mm, 2mm, 2mm)
}
rack = union([for suffix in 0..4 { slot_{suffix} }])
root {source: rack}
"#;
    assert_unused_loops(source, &[]);
}

#[test]
fn interpolation_is_visited_in_template_parameter_names() {
    let source = r#"bzi 1
param width_0: length = 2mm
for index in 0..1 { body = box($"width_{index}", 2mm, 2mm) }
root {source: body}
"#;
    assert_unused_loops(source, &[]);
}

#[test]
fn interpolation_is_visited_in_values_of_computed_record_fields() {
    let source = r#"bzi 1
let name_key = "name"
let children_key = "children"
let translate_key = "translate"
body = box(2mm, 2mm, 2mm)
root {source: body, "{children_key}": [for index in 0..2 {
    if true { {source: body, "{name_key}": "label_{index}"} }
}]}
for offset in 1..2 {
    root {source: body, transform: {"{translate_key}": [offset, 0, 0]}}
}
for literal in 0..1 { root {source: body, name: literal} }
"#;
    assert_unused_loops(source, &["literal"]);
    let parsed = parse(source).unwrap();
    assert_eq!(
        parsed.recipe().roots[0].children[1].name.as_deref(),
        Some("label_1")
    );
    assert_eq!(
        parsed.recipe().roots[1].transform.translate,
        [1.0, 0.0, 0.0]
    );
    assert_eq!(parsed.recipe().roots[2].name.as_deref(), Some("literal"));
}

#[test]
fn interpolation_uses_active_loop_indices_and_ignores_escaped_braces() {
    let source = r#"bzi 1
body = box(2mm, 2mm, 2mm)
let same = "outside"
for same in 0..1 {
    let same = "local"
    root {source: body, name: "same_{same}"}
}
for nested in 0..1 {
    if true {
        let nested = "local"
        root {source: body, name: "nested_{nested}"}
    }
}
for unused in 0..1 { root {source: body, name: "{{unused}}"} }
roots [for splice in 0..1 {
    let splice = "local"
    {source: body, name: "splice_{splice}"}
}]
root {source: body, name: "same_{same}"}
"#;
    assert_unused_loops(source, &["unused"]);
    let parsed = parse(source).unwrap();
    let names: Vec<_> = parsed
        .recipe()
        .roots
        .iter()
        .map(|root| root.name.as_deref().unwrap())
        .collect();
    assert_eq!(
        names,
        ["same_0", "nested_0", "{unused}", "splice_0", "same_outside"]
    );
}

const PROFILE: &str = "profile {outer: [[0, 0], [2mm, 0], [2mm, 10mm], [0, 10mm]]}";

#[test]
fn omitted_let_before_profile_suggests_binding_syntax() {
    let hint = "profiles are bound with 'let', e.g. 'let p = profile { ... }'";
    for separator in [" = ", " =\n    "] {
        let source = format!("bzi 1\np{separator}{PROFILE}\n");
        let error = parse(&source).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::InvalidRecipe);
        assert_eq!(error.error.message, hint);
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], "p");
        assert!(check(&source).diagnostics.iter().any(|d| d.message == hint));
    }
    assert!(parse(&extrusion_source("top_chamfer", "0.5mm")).is_ok());
    let source = "bzi 1\nprofile = box(2mm, 2mm, 2mm)\nroot {source: profile}";
    assert!(parse(source).is_ok());
}

fn extrusion_source(chamfer: &str, size: &str) -> String {
    format!(
        "bzi 1\nlet p = {PROFILE}\nbody = extrude {{profile: p, height: 20mm, {chamfer}: {size}}}\nroot {{source: body}}"
    )
}

fn compile(
    source: &str,
    budget: &ModelBudget,
    control: CsgControl<'_>,
) -> Result<CompiledModel, TextError> {
    parse(source)?.compile(
        source,
        budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        control,
    )
}

#[test]
fn oversized_extrusion_chamfers_report_the_cap_and_inset_distance() {
    let budget = ModelBudget::default();
    let control = CsgControl::default();
    compile(&extrusion_source("top_chamfer", "0.5mm"), &budget, control).unwrap();
    for (cap, size, meters) in [
        ("top_chamfer", "2mm", "0.002 m"),
        ("top_chamfer", "6mm", "0.006 m"),
        ("bottom_chamfer", "1mm", "0.001 m"),
        ("bottom_chamfer", "2mm", "0.002 m"),
    ] {
        let source = extrusion_source(cap, size);
        let error = compile(&source, &budget, control).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::InvalidBevel, "{error}");
        let message = &error.error.message;
        for expected in [cap, meters, "local wall thickness", "minimum radius"] {
            assert!(message.contains(expected), "{error}");
        }
        assert!(!message.contains("counterclockwise"), "{error}");
    }
}

#[test]
fn compile_errors_display_the_authored_owner_and_keep_the_source_location() {
    let extrusion = "extrude {profile: rect(2mm, 10mm), height: 20mm, top_chamfer: 2mm}";
    for (source, generated_prefix, owner, line) in [
        (
            format!("bzi 1\nnode {{ source: {extrusion} }}"),
            "__bzi.__d",
            None,
            2,
        ),
        (
            format!(
                "bzi 1\npart chamfered() -> shape {{\n    {extrusion}\n}}\ntorso_bodice = chamfered()\nnode {{ source: torso_bodice }}"
            ),
            "torso_bodice.__s",
            Some("torso_bodice"),
            3,
        ),
        (
            format!(
                "bzi 1\nmain_receiver = {extrusion}\n    | translate(0, 0, 1mm)\nnode {{ source: main_receiver }}"
            ),
            "main_receiver.__pipe_",
            Some("main_receiver"),
            2,
        ),
    ] {
        let error = compile(&source, &ModelBudget::default(), CsgControl::default()).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::InvalidBevel, "{error}");
        let raw_node = error.error.node.as_deref().unwrap();
        assert!(raw_node.starts_with(generated_prefix), "{raw_node}");
        assert_eq!(error.position.unwrap().line, line, "{error}");
        let display = error.to_string();
        assert!(!display.contains(raw_node), "{display}");
        if let Some(owner) = owner {
            assert!(display.ends_with(&format!(" (node: {owner})")), "{display}");
        } else {
            assert!(!display.contains("(node:"), "{display}");
        }
    }
}

#[test]
fn extrusion_preserves_profile_budget_and_cancellation_errors() {
    let source = extrusion_source("top_chamfer", "2mm");
    let control = CsgControl::default();
    let budget = ModelBudget::default();
    let clockwise = source.replace(
        "[2mm, 0], [2mm, 10mm], [0, 10mm]",
        "[0, 10mm], [2mm, 10mm], [2mm, 0]",
    );
    // `.bzi` normalizes clockwise outer loops automatically, then catches the oversized chamfer.
    let error = compile(&clockwise, &budget, control).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::InvalidBevel, "{error}");
    assert!(error.error.message.contains("top_chamfer"), "{error}");

    let bowtie = source.replace(
        "[2mm, 0], [2mm, 10mm], [0, 10mm]",
        "[2mm, 10mm], [2mm, 0], [0, 10mm]",
    );
    let error = compile(&bowtie, &budget, control).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::InvalidProfile, "{error}");

    let small_budget = ModelBudget {
        max_profile_points: 3,
        ..budget
    };
    let error = compile(&source, &small_budget, control).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded, "{error}");

    let cancel = CancellationToken::default();
    cancel.cancel();
    let control = CsgControl {
        cancel: Some(&cancel),
        ..control
    };
    let error = compile(&source, &budget, control).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::Cancelled, "{error}");
}

#[test]
fn formatter_indents_pipe_stages_and_keeps_short_arithmetic_flat() {
    let source = r#"bzi 1
let a = 10mm
let b = 4mm
let w = 80mm
body=box(a+b,w/2,10mm)
|translate(a+b,0,w/2)|rotate(0,0,90deg)
root {source: body, name: "assembly housing with a long enough name to wrap the placement record", translate: [a+b,w/2,0]}
"#;
    let model = ModelBudget::default();
    let text = TextParseBudget::default();
    let formatted = format_source_bzi(source, &model, &text).unwrap();
    assert!(
        formatted.contains(
            "body = box(a + b, w / 2, 10mm)\n  | translate(a + b, 0, w / 2)\n  | rotate(0, 0, 90deg)"
        ),
        "{formatted}"
    );
    assert!(
        formatted.contains("translate: [a + b, w / 2, 0]"),
        "{formatted}"
    );
    assert_eq!(
        format_source_bzi(&formatted, &model, &text).unwrap(),
        formatted
    );
    assert_eq!(
        parse(source).unwrap().recipe().digest().unwrap(),
        parse(&formatted).unwrap().recipe().digest().unwrap()
    );
}
