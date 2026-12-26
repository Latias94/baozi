use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::recipe::metadata::ValueDimension;
use baozi_model::recipe::text::{
    LoopIterValue, NullResolver, TextParseBudget, check_recipe_bzi, format_recipe_bzi_with_ledger,
    parse_bzi_cli_param_value, parse_bzi_param_declarations, parse_recipe_bzi,
    parse_recipe_bzi_with_params_and_ledger, parse_recipe_bzi_with_raw_params, patch_bzi_overrides,
};
use baozi_model::recipe::{ParamKind, ParamValue, Recipe, TemplateBudget};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

#[test]
fn non_record_params_are_positioned_errors() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    for params in ["params {} + 1", "params {}[0]"] {
        let source = format!("bzi 1\n{params}\n");
        let error = parse_recipe_bzi(&source, &budget, &limits, &templates).unwrap_err();
        assert_eq!(error.position.unwrap().line, 2);
        let report = check_recipe_bzi(
            &source,
            &BTreeMap::new(),
            &budget,
            &limits,
            &templates,
            CsgControl::default(),
            &NullResolver,
        );
        assert_eq!(report.diagnostics[0].location.unwrap().line, 2);
    }
}

#[test]
fn legacy_expression_steps_are_returned_by_parse_and_check() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let parse_steps = |source: &str| {
        parse_recipe_bzi_with_params_and_ledger(
            source,
            &BTreeMap::new(),
            &mut ModelLedger::new(&budget),
            &limits,
            &templates,
            CsgControl::default(),
            &NullResolver,
        )
        .unwrap()
        .1
        .eval_steps
    };
    let marker = "bzi 1\nparam w: float = 1.0\nblock = box($w, 1, 1)";
    let expr = "bzi 1\nparam w: float = 1.0\nblock = box($(w + 2), 1, 1)";
    let steps = parse_steps(expr);
    assert!(steps > parse_steps(marker));
    let report = check_recipe_bzi(
        expr,
        &BTreeMap::new(),
        &budget,
        &limits,
        &templates,
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.lowered_digest.is_some(), "{:?}", report.diagnostics);
    assert_eq!(report.stats.eval_steps, steps);
}

#[test]
fn explicit_uint_overrides_preserve_signedness_and_source() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let parse = |source: &str| parse_recipe_bzi(source, &budget, &limits, &templates).unwrap();
    for (spelling, expected, updated) in [
        ("2", ParamValue::Int(2), ParamValue::Int(3)),
        ("int(2)", ParamValue::Int(2), ParamValue::Int(3)),
        ("uint(2)", ParamValue::Uint(2), ParamValue::Uint(3)),
    ] {
        let source = format!("bzi 1\r\nparam n: uint = 1; override n = {spelling} # keep\r\n");
        let parsed = parse(&source);
        assert_eq!(parsed.param_overrides["n"], expected);
        assert_eq!(parsed.resolved.resolved_params["n"], ParamValue::Uint(2));
        let patched = patch_bzi_overrides(
            &source,
            &parsed.param_overrides,
            &budget,
            &limits,
            &templates,
        )
        .unwrap();
        assert_eq!(patched, source);
        let readback = parse(&patched);
        assert_eq!(readback.param_overrides, parsed.param_overrides);
        assert_eq!(
            readback.resolved.resolved_params,
            parsed.resolved.resolved_params
        );
        assert_eq!(
            readback.recipe().digest().unwrap(),
            parsed.recipe().digest().unwrap()
        );
        let values = BTreeMap::from([("n".into(), updated)]);
        let patched = patch_bzi_overrides(&source, &values, &budget, &limits, &templates).unwrap();
        assert!(patched.ends_with(" # keep\r\n"));
        let readback = parse(&patched);
        assert_eq!(readback.param_overrides, values);
        assert_eq!(readback.resolved.resolved_params["n"], ParamValue::Uint(3));
    }
}

#[test]
fn cst_and_full_cli_paths_share_strict_decimal_parsing() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&budget);
    let source = "bzi 1\nparam gap: length = 1mm\nparams { tilt: {type: float, default: 1deg} }";
    let declarations = parse_bzi_param_declarations(
        &format!("{source}\nassert false\n"),
        &mut ledger,
        &limits,
        control,
    )
    .unwrap();
    assert_eq!(declarations["gap"].kind, ParamKind::Float);
    assert_eq!(declarations["gap"].dimension, ValueDimension::LengthMeters);
    assert_eq!(declarations["tilt"].dimension, ValueDimension::AngleDegrees);
    let parse_full = |name: &str, raw: &str| {
        parse_recipe_bzi_with_raw_params(
            source,
            &[(name.into(), raw.into())],
            &budget,
            &limits,
            &templates,
        )
        .map(|recipe| recipe.param_overrides[name].clone())
    };
    for raw in [
        "1x2mm", "1+2mm", "1..2mm", "mm", "1e", "1e+mm", "1mm ", ".mm",
    ] {
        assert_eq!(
            parse_bzi_cli_param_value(&declarations["gap"], raw, &mut ledger)
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe,
            "{raw}"
        );
        assert_eq!(
            parse_full("gap", raw).unwrap_err().error.kind,
            ModelErrorKind::InvalidRecipe,
            "{raw}"
        );
    }
    for (name, raw, expected) in [
        ("gap", "9mm", f64::from_bits(0x3f826e978d4fdf3b)),
        ("gap", "1.5e-2m", 0.015),
        ("gap", "+.5E+1mm", 0.005),
        ("tilt", "-1e-14deg", -1e-14),
        ("tilt", "-0.deg", -0.0),
    ] {
        let values = [
            parse_bzi_cli_param_value(&declarations[name], raw, &mut ledger).unwrap(),
            parse_full(name, raw).unwrap(),
        ];
        for value in values {
            let ParamValue::Float(value) = value else {
                panic!("expected float")
            };
            assert_eq!(value.to_bits(), expected.to_bits(), "{raw}");
        }
    }
}

#[test]
fn shared_json_and_bzi_helpers_use_cumulative_limits() {
    let mut budget = ModelBudget::default();
    budget.max_nodes = 2;
    let limits = TextParseBudget::for_model(&budget);
    let templates = TemplateBudget::default();
    let mut ledger = ModelLedger::new(&budget);
    let bytes = br#"{"schema_version":1,"params":{"w":{"type":"float","default":1}},"defs":{"block":{"op":"box","size":[{"$param":"w"},1,1]}}}"#;
    let typed = BTreeMap::from([("w".into(), ParamValue::Float(2.0))]);
    let first =
        Recipe::from_json_with_params_and_ledger(bytes, &typed, &mut ledger, &templates).unwrap();
    let second = Recipe::from_json_with_cli_params_and_ledger(
        bytes,
        &[("w".into(), "2".into())],
        &mut ledger,
        &templates,
    )
    .unwrap();
    assert_eq!(first.resolved_params, second.resolved_params);
    assert_eq!(ledger.usage().nodes, 2);
    let canonical = first
        .recipe
        .canonical_json_with_ledger(&mut ledger)
        .unwrap();
    assert_eq!(canonical, second.recipe.to_canonical_json().unwrap());
    assert_eq!(
        ledger.usage().recipe_bytes,
        2 * bytes.len() + canonical.len()
    );
    let control = CsgControl::default();
    let format = |ledger: &mut ModelLedger| {
        format_recipe_bzi_with_ledger(&first.recipe, ledger, &limits, &templates, control)
    };
    assert_eq!(
        format(&mut ledger).unwrap_err().error.kind,
        ModelErrorKind::BudgetExceeded
    );
    let mut ledger = ModelLedger::new(&budget);
    let source = format(&mut ledger).unwrap();
    assert_eq!(ledger.usage().nodes, 1);
    let parsed = parse_recipe_bzi(&source, &budget, &limits, &templates).unwrap();
    assert_eq!(parsed.recipe().to_canonical_json().unwrap(), canonical);
}

#[test]
fn text_error_exposes_signed_iteration_context() {
    let source = "bzi 1\nfor i in -1..1 { assert i >= 0 }";
    let error = parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap_err();
    assert_eq!(
        error.iteration_context(),
        &[("i".into(), LoopIterValue::Signed(-1))]
    );
    assert!(error.to_string().contains("loop iterations [-1]"));
    assert!(!error.to_string().contains("18446744073709551615"));
}

#[test]
fn lowered_template_preserves_final_palette_indices_for_literal_selectors() {
    let source = r#"bzi 1
material "é" {base_color: [1,0,0,1]}
part ornament() -> shape {
    material coat {base_color: [0,0,1,1]}
    box(5mm, 5mm, 5mm) | paint(all, coat)
}
extra = ornament()
blank = box(10mm, 10mm, 10mm)
selected = paint_material {source: blank, selector: {material: 1}, material: "é"}
"#;
    let budget = ModelBudget::default();
    let parsed = parse_recipe_bzi(
        source,
        &budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap();
    let lowered: serde_json::Value = serde_json::from_str(&parsed.template_json).unwrap();
    assert_eq!(lowered["defs"]["selected"]["selector"]["material"], 2);
    let readback = Recipe::from_json_bounded(parsed.template_json.as_bytes(), &budget).unwrap();
    assert_eq!(
        readback.digest().unwrap(),
        parsed.recipe().digest().unwrap()
    );
}
