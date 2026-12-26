use std::collections::BTreeMap;

use baozi_core::CancellationToken;
use baozi_model::csg::CsgControl;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    LoopIterValue, NullResolver, SourceResolver, TextCheckReport, TextDiagnosticSeverity,
    TextParseBudget, check_recipe_bzi, check_recipe_bzi_with_cli_params, parse_recipe_bzi,
    parse_recipe_bzi_with_control,
};
use baozi_model::{ModelBudget, ModelError, ModelErrorKind};

fn check(source: &str) -> TextCheckReport {
    check_with_limits(source, &TextParseBudget::default())
}

fn check_with_limits(source: &str, limits: &TextParseBudget) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &BTreeMap::new(),
        &ModelBudget::default(),
        limits,
        &TemplateBudget::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

#[test]
fn nested_selector_splices_keep_loop_scopes_on_a_two_mib_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let selector = (0..52).rev().fold("{dihedral_angle_gt: i51}".to_owned(), |inner, n| {
                format!("{{and: [for i{n} in 0..1 {{ {inner} }}]}}")
            });
            let source = format!(
                "bzi 1\nbase = box(1,1,1)\nout = bevel_edges {{source: base, selector: {selector}, width: 0.1}}"
            );
            let report = check(&source);
            assert!(report.lowered_digest.is_some(), "{:?}", report.diagnostics);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn untaken_and_empty_blocks_are_type_checked_but_never_executed() {
    let report = check(
        "bzi 1\nif false { let invalid = 10mm + 1 }\nfor ix in 0..0 { let invalid: bool = 1m }",
    );
    assert!(report.lowered_digest.is_none());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "bzi.dimension_mismatch")
    );
    assert!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.severity == TextDiagnosticSeverity::Error)
            .count()
            >= 2
    );
    let report =
        check("bzi 1\nif false { let never = 1.0 / 0.0 }\nassert true || (1.0 / 0.0 > 0.0)");
    assert!(report.lowered_digest.is_some(), "{:#?}", report.diagnostics);
    assert!(
        !report
            .diagnostics
            .iter()
            .any(|d| d.code == "bzi.math_domain_error")
    );
}

#[test]
fn exclusive_definitions_and_hoisted_unit_overrides_produce_the_parse_digest() {
    let source = r#"bzi 1
if width > 15mm { block = box(width, 1m, 1m) }
else { block = box(15mm, 1m, 1m) }
root {source: block}
param width: length = 10mm [0m..1m]
override width = float(0.02)
"#;
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let template_limits = TemplateBudget::default();
    let parsed = parse_recipe_bzi_with_control(
        source,
        &budget,
        &limits,
        &template_limits,
        CsgControl::default(),
        &NullResolver,
    )
    .unwrap();
    let report = check_recipe_bzi_with_cli_params(
        source,
        &[("width".into(), "2cm".into())],
        &budget,
        &limits,
        &template_limits,
        CsgControl::default(),
        &NullResolver,
    );
    assert_eq!(
        report.lowered_digest,
        Some(parsed.recipe().digest().unwrap()),
        "{:#?}",
        report.diagnostics
    );
    assert!(
        !report
            .diagnostics
            .iter()
            .any(|d| d.code == "bzi.duplicate_name" || d.code == "bzi.constant_condition")
    );
}

#[test]
fn multiline_operators_check_and_evaluate_like_inline_operators() {
    let source = r#"bzi 1
param layer: int = 1
fn eligible(x: int) -> bool {
    x == 0
        || x == 2
        && x > 1
}
fn offset(x: int) -> int {
    let y = +x
    -y
}
part block() -> shape {
    box(10mm, 10mm, 10mm)
        | translate(2mm, 0, 0)
}
material mat { base_color: [0.2, 0.3, 0.4, 1] }
let in_crown = (layer == 0 && layer <= 6)
    # Keep the two cases visually separate.
    || (layer == 1 && layer <= 7)
assert in_crown && eligible(0) && eligible(2) && !eligible(3)
assert offset(3) == -3
let config = { enabled: in_crown
    && !eligible(layer) }
if config.enabled
    && layer == 1 {
    a = block()
        | paint(all, mat)
    b = box(20mm, 10mm, 10mm)
    node { source: a }
    node { source: b }
}
"#;
    let report = check(source);
    assert!(report.passed(), "{:#?}", report.diagnostics);
    let inline = source
        .replace("\n    # Keep the two cases visually separate.", "")
        .replace("\n        |", " |")
        .replace("\n        &&", " &&")
        .replace("\n    ||", " ||")
        .replace("\n    &&", " &&");
    let parse = |source| {
        parse_recipe_bzi(
            source,
            &ModelBudget::default(),
            &TextParseBudget::default(),
            &TemplateBudget::default(),
        )
        .unwrap()
    };
    let parsed = parse(source);
    let digest = parsed.recipe().digest().unwrap();
    assert_eq!(digest, parse(&inline).recipe().digest().unwrap());
    assert_eq!(report.lowered_digest, Some(digest));
    assert_eq!(parsed.recipe().roots.len(), 2);
    assert!(parsed.recipe().defs.contains_key("a"));
    assert!(parsed.recipe().defs.contains_key("b"));
}

#[test]
fn retention_does_not_hide_errors_and_recovery_reaches_later_statements() {
    let source = "bzi 1\nparam count: uint =\nassert ;\nlet later: bool = 1m\n";
    let report = check(source);
    assert!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.severity == TextDiagnosticSeverity::Error)
            .count()
            >= 2
    );
    let report = check_with_limits(source, &{
        let mut budget = TextParseBudget::default();
        budget.max_diagnostics = 0;
        budget
    });
    assert!(report.diagnostics.is_empty());
    assert!(report.dropped_diagnostics >= 2);
    assert_eq!(
        report.max_dropped_severity,
        Some(TextDiagnosticSeverity::Error)
    );
    assert!(report.lowered_digest.is_none());
}

#[test]
fn lints_are_positioned_and_pure_definition_libraries_are_exempt() {
    let source = "\u{feff}# 你好\r\nbzi 1\r\n\
        param unused: float = 1.0\r\n\
        fn unused_fn(unused_arg: int) -> int { 4 }\r\n\
        part unused_part() -> shape { box(1m, 1m, 1m) }\r\n\
        let label = 42\r\n\
        name = label\r\n\
        let rounded = round(15mm)\r\n\
        let equals = 0.5 == 0.5\r\n\
        if false { let label = \"shadow\" }\r\n\
        for unused_ix in 2..1 {}\r\n\
        use = box(1,1m,1m)\r\n\
        live = box(1m,1m,1m)\r\n\
        material unused_material {}\r\n\
        root {source: live}\r\n";
    let report = check(source);
    assert!(report.lowered_digest.is_some(), "{:#?}", report.diagnostics);
    for expected in [
        "bzi.unused_param",
        "bzi.unused_fn",
        "bzi.unused_argument",
        "bzi.unused_part",
        "bzi.unused_let",
        "bzi.unused_loop_var",
        "bzi.unused_def",
        "bzi.unused_material",
        "bzi.shadowed_binding",
        "bzi.constant_condition",
        "bzi.empty_loop",
        "bzi.reserved_keyword",
        "bzi.unquoted_name_shadow",
        "bzi.float_equality",
        "bzi.implicit_unit_literal",
        "bzi.submeter_rounding_hint",
    ] {
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|d| d.code == expected)
            .unwrap_or_else(|| panic!("missing {expected}: {:#?}", report.diagnostics));
        assert!(diagnostic.span.is_some() && diagnostic.location.is_some());
    }
    let library = check("bzi 1\npart = box(1m,1m,1m)");
    assert!(
        !library
            .diagnostics
            .iter()
            .any(|d| d.code == "bzi.unused_def")
    );
}

#[test]
fn assembly_body_uses_outer_geometry_through_visuals_collisions_and_expressions() {
    let source = r#"bzi 1
visual = box(15mm, 10mm, 10mm)
hitbox = box(16mm, 11mm, 11mm)
detail = box(8mm, 8mm, 8mm)
assembly unit() {
    node { name: body, source: visual, collision: hitbox, rigid_body: { kind: static } }
    node { source: translate(detail, 20mm, 0mm, 0mm) }
    unused = box(4mm, 4mm, 4mm)
    node { source: unused, translate: [40mm, 0mm, 0mm] }
}
node { assembly: unit() }
"#;
    for (source, expected) in [
        (source.to_owned(), None),
        (
            source.replace(
                "assembly unit()",
                "unused = box(2mm, 2mm, 2mm)\nassembly unit()",
            ),
            Some("unused"),
        ),
    ] {
        let report = check(&source);
        assert!(report.passed(), "{:#?}", report.diagnostics);
        let unused: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|d| d.code == "bzi.unused_def")
            .collect();
        assert_eq!(unused.len(), usize::from(expected.is_some()), "{unused:#?}");
        if let Some(expected) = expected {
            let span = unused[0].span.unwrap();
            assert_eq!(&source[span.start..span.end], expected);
            assert_eq!(span.start, source.find(expected).unwrap());
        }
    }
}

#[test]
fn check_warns_when_an_unlit_material_sets_emissive_strength() {
    for (material, expected) in [
        ("unlit: true, emissive_strength: 2.0", true),
        ("unlit: true", false),
        ("unlit: false, emissive_strength: 2.0", false),
    ] {
        let source = format!(
            "bzi 1\nmaterial m {{ base_color: [1,1,1,1], {material} }}\nbody = box(1m,1m,1m)\nnode {{ source: body, material: m }}\n"
        );
        let report = check(&source);
        assert!(report.passed(), "{:#?}", report.diagnostics);
        let warnings: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == TextDiagnosticSeverity::Warning)
            .collect();
        assert_eq!(warnings.len(), usize::from(expected), "{warnings:#?}");
        if let Some(warning) = warnings.first() {
            assert_eq!(warning.code, "bzi.unlit_emissive_strength");
            assert_eq!(
                warning.hint.as_deref(),
                Some(
                    "KHR_materials_unlit ignores emissive_strength in glTF; remove emissive_strength or set unlit: false."
                )
            );
        }
    }
}

#[test]
fn unquoted_name_shadow_requires_a_scalar_binding() {
    let geometry = r#"bzi 1
receiver = box(10mm, 10mm, 10mm)
node { name: receiver, source: receiver }
let cutter = box(10mm, 10mm, 10mm)
node { name: cutter, source: cutter }
let outline = rect(10mm, 10mm)
plate = outline | extrude(2mm)
node { name: outline, source: plate }
"#;
    let report = check(geometry);
    assert!(report.lowered_digest.is_some(), "{:#?}", report.diagnostics);
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);

    let source = format!(
        "{geometry}let i = 1\nnode {{ name: i, source: receiver }}\n\
         param count: int = 1\nnode {{ name: count, source: receiver }}\n\
         for index in 0..1 {{ node {{ name: index, source: receiver }} }}"
    );
    let report = check(&source);
    assert!(report.lowered_digest.is_some(), "{:#?}", report.diagnostics);
    let names: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.code == "bzi.unquoted_name_shadow")
        .map(|d| {
            let span = d.span.unwrap();
            &source[span.start..span.end]
        })
        .collect();
    assert_eq!(names, ["i", "count", "index"]);
}

#[test]
fn reports_signed_and_unsigned_active_loop_values_with_their_names() {
    let report =
        check("bzi 1\nparam end: uint = 2\nfor ix in -1..1 { for j in 1..end { assert ix >= 0 } }");
    let error = report
        .diagnostics
        .iter()
        .find(|d| d.code == "bzi.assertion_failed")
        .unwrap_or_else(|| panic!("{:#?}", report.diagnostics));
    assert_eq!(
        error.loop_iterations,
        [
            ("ix".to_owned(), LoopIterValue::Signed(-1)),
            ("j".to_owned(), LoopIterValue::Unsigned(1)),
        ]
    );
    assert_eq!(
        serde_json::to_string(&error.loop_iterations).unwrap(),
        r#"[["ix",-1],["j",1]]"#
    );
}

#[test]
fn external_anchor_validation_is_deferred_and_module_resolution_is_never_called() {
    struct NoIo;
    impl SourceResolver for NoIo {
        fn resolve(&self, logical_ref: &str) -> Result<Option<String>, ModelError> {
            panic!("unexpected source resolution: {logical_ref}");
        }
    }
    let source = r#"bzi 1
external = external_part("unavailable")
piece = box(1m,1m,1m)
joined = external | attach_socket {target_socket: anchor(top_center), child: piece, child_socket: anchor(bottom_center)}
root {source: joined}
"#;
    let report = check_recipe_bzi(
        source,
        &BTreeMap::new(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        CsgControl::default(),
        &NoIo,
    );
    assert!(report.lowered_digest.is_some(), "{:#?}", report.diagnostics);
    let invalid = check(&source.replace("anchor(top_center)", "named(missing)"));
    assert!(invalid.lowered_digest.is_none());
    assert!(
        invalid
            .diagnostics
            .iter()
            .any(|d| d.severity == TextDiagnosticSeverity::Error)
    );
}

#[test]
fn natural_and_legacy_evaluation_share_one_budget_and_control() {
    let source = "bzi 1\nparam w: float = 1.0\nlet n = 1 + 2\npart = box($(w + 2),1m,1m)";
    assert!(check(source).lowered_digest.is_some());
    let limited = check_with_limits(source, &{
        let mut budget = TextParseBudget::default();
        budget.max_eval_steps = 4;
        budget
    });
    assert!(limited.lowered_digest.is_none());
    assert!(
        limited
            .diagnostics
            .iter()
            .any(|d| d.code == "bzi.budget_exceeded")
    );
    let cancel = CancellationToken::default();
    cancel.cancel();
    let control = CsgControl::new(Some(&cancel), None);
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let report = check_recipe_bzi(
        source,
        &BTreeMap::new(),
        &budget,
        &limits,
        &templates,
        control,
        &NullResolver,
    );
    assert_eq!(report.diagnostics[0].code, "bzi.cancelled");
    let error =
        parse_recipe_bzi_with_control(source, &budget, &limits, &templates, control, &NullResolver)
            .unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::Cancelled);
}

#[test]
fn validates_def_references_in_untaken_branches() {
    let source =
        "bzi 1\nif false {\n  a = mirror(b, x)\n  b = mirror(a, x)\n  root {source: absent}\n}";
    let report = check(source);
    for (code, reference) in [
        ("bzi.definition_cycle", "a"),
        ("bzi.unknown_definition", "absent"),
    ] {
        let diagnostic = report.diagnostics.iter().find(|d| d.code == code).unwrap();
        let span = diagnostic.span.unwrap();
        assert_eq!(&source[span.start..span.end], reference);
    }
    let report = check(
        r#"bzi 1
if true { a = mirror(middle, x); b = box(1m, 1m, 1m) }
else { a = box(1m, 1m, 1m); b = mirror(tail, x) }
middle = mirror(b, x)
tail = mirror(a, x)
"#,
    );
    assert!(report.lowered_digest.is_some(), "{:?}", report.diagnostics);
}

#[test]
fn validates_interpolation_and_reserved_callables_in_untaken_code() {
    let report = check(
        r#"bzi 1
fn min(a: int, b: int) -> int { a }
part union(a: shape, b: shape) -> shape { a }
if false {
    let flag = true
    let missing = "\u007babsent}"
    let wrong = "{flag}"
    let unclosed = "{flag"
    let unopened = "flag}"
    let escaped = "{{absent}}"
}
"#,
    );
    for (code, count) in [
        ("bzi.reserved_callable", 2),
        ("bzi.unknown_binding", 1),
        ("bzi.type_mismatch", 1),
        ("bzi.invalid_interpolation", 2),
    ] {
        assert_eq!(
            report.diagnostics.iter().filter(|d| d.code == code).count(),
            count,
            "{:?}",
            report.diagnostics
        );
    }
}

#[test]
fn decodes_record_keys_and_validates_fixed_lengths_and_exclusive_fields() {
    let valid = r#"bzi 1
base = box {"si\u007ae": [for i in 1..3 { i }, if true { 3m }]}
fitted = fit_bounds {source: base, target_extent_m: null, fit_box_m: [1m, 2m, 3m]}
"#;
    let report = check(valid);
    assert!(report.lowered_digest.is_some(), "{:?}", report.diagnostics);
    for fields in ["", ", target_extent_m: 1m, fit_box_m: [1m, 2m, 3m]"] {
        let report = check(&format!(
            "{valid}\nif false {{ invalid = fit_bounds {{source: base{fields}}} }}"
        ));
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "bzi.exactly_one_field"),
            "{:?}",
            report.diagnostics
        );
    }
    let report = check(&valid.replace("1..3", "1..4"));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "bzi.type_mismatch")
    );
}

#[test]
fn single_placement_conditionals_work_in_roots_and_children() {
    let source = r#"bzi 1
param enabled: bool = false
a = box(1m, 1m, 1m)
b = box(2m, 2m, 2m)
assembly = group {children: [if enabled { {source: a} } else { {source: b} }]}
roots [if enabled { {source: a} } else { {source: assembly} }]
"#;
    let report = check(source);
    assert!(report.lowered_digest.is_some(), "{:?}", report.diagnostics);
    let report = check(&source.replace("{source: a}", "{source: a, invalid: true}"));
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.code == "bzi.unknown_field")
            .count(),
        2
    );
}

#[test]
fn repeated_group_child_names_stay_global_and_get_a_reuse_hint() {
    let source = r#"bzi 1
body = box(1m, 1m, 1m)
unit = group { children: [node { source: body, name: pin }] }
node { source: unit, name: left }
"#;
    let single = format!(
        "{source}motion {{ target: pin, kind: spin, duration: 1s, start_time: 0s, \
         axis: [0, 0, 1], start_angle_deg: 0deg, angle: 45deg }}"
    );
    let single = check(&single);
    assert!(single.passed(), "{:?}", single.diagnostics);

    let repeated = format!("{source}node {{ source: unit, name: right }}");
    let report = check(&repeated);
    assert!(!report.passed());
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|d| d.code == "bzi.duplicate_name")
        .unwrap_or_else(|| panic!("{:?}", report.diagnostics));
    assert!(
        diagnostic
            .message
            .starts_with("duplicate node name \"pin\" after expansion")
    );
    let span = diagnostic.span.unwrap();
    assert_eq!(&repeated[span.start..span.end], "pin");
    let hint = diagnostic.hint.as_deref().expect("placement reuse hint");
    for action in ["Omit", "name:", "group", "assembly", "prefix:"] {
        assert!(hint.contains(action), "{hint}");
    }
    let error = parse_recipe_bzi(
        &repeated,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap_err();
    assert_eq!(error.code(), Some("bzi.duplicate_name"));
    assert!(error.to_string().contains(hint), "{error}");
    assert!(check(&repeated.replace(", name: pin", "")).passed());

    let prefixed = r#"bzi 1
body = box(1m, 1m, 1m)
unit = group { children: [node { source: body, name: pin }] }
assembly reusable() { node { source: unit } }
node { assembly: reusable(), prefix: "left_" }
node { assembly: reusable(), prefix: "right_" }
"#;
    let prefixed = check(prefixed);
    assert!(prefixed.passed(), "{:?}", prefixed.diagnostics);
}

#[test]
fn invalid_deform_anchor_emits_single_diagnostic() {
    for source in [
        "bzi 1\nb = box(10mm, 2mm, 2mm) | deform { deform: { kind: bend, anchor: bogus, axis: x, bend_axis: z, angle: 30deg } }\nnode { source: b }\n",
        "bzi 1\nb = box(10mm, 2mm, 2mm) | deform(kind = bend, anchor = bogus, axis = x, bend_axis = z, angle = 30deg)\nnode { source: b }\n",
    ] {
        let report = check(source);
        assert_eq!(
            report.diagnostics.len(),
            1,
            "expected a single diagnostic, got: {:?}",
            report.diagnostics
        );
        assert_eq!(report.diagnostics[0].code, "bzi.invalid_deform_anchor");
    }
}

#[test]
fn override_names_cannot_change_diagnostic_codes() {
    for name in ["division by zero", "reserved keyword"] {
        let report = check_recipe_bzi_with_cli_params(
            "bzi 1",
            &[(name.into(), "1".into())],
            &ModelBudget::default(),
            &TextParseBudget::default(),
            &TemplateBudget::default(),
            CsgControl::default(),
            &NullResolver,
        );
        assert_eq!(report.diagnostics[0].code, "bzi.unknown_parameter");
        assert!(report.diagnostics[0].message.contains(name));
        let typed = |source: &str| {
            check_recipe_bzi(
                source,
                &BTreeMap::from([(name.into(), baozi_model::recipe::ParamValue::Bool(true))]),
                &ModelBudget::default(),
                &TextParseBudget::default(),
                &TemplateBudget::default(),
                CsgControl::default(),
                &NullResolver,
            )
        };
        assert_eq!(typed("bzi 1").diagnostics[0].code, "bzi.unknown_parameter");
        let invalid = typed(&format!("bzi 1\nparam {name:?}: float = 1.0"));
        assert_eq!(invalid.diagnostics[0].code, "bzi.invalid_recipe");
        assert!(invalid.diagnostics[0].message.contains(name));
    }
    for source in [
        "bzi 1\nlet x = 1.0 / 0.0",
        "bzi 1\npart = box($(1 / 0),1,1)",
    ] {
        let report = check(source);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "bzi.math_domain_error"),
            "{:?}",
            report.diagnostics
        );
    }
}

#[test]
fn legacy_module_provider_receives_only_remaining_bytes() {
    struct Bounded;
    impl SourceResolver for Bounded {
        fn resolve(&self, _: &str) -> Result<Option<String>, ModelError> {
            panic!("unbounded read")
        }
        fn resolve_bounded(
            &self,
            id: &str,
            max_bytes: usize,
        ) -> Result<Option<String>, ModelError> {
            assert_eq!(id, "part.bzi");
            assert_eq!(max_bytes, 5);
            Ok(Some("bzi 1".into()))
        }
    }
    let source = "bzi 1\nuse \"./part.bzi\" as part";
    let mut limits = TextParseBudget::default();
    limits.max_source_bytes = source.len() + 5;
    parse_recipe_bzi_with_control(
        source,
        &ModelBudget::default(),
        &limits,
        &TemplateBudget::default(),
        CsgControl::default(),
        &Bounded,
    )
    .unwrap();
}
