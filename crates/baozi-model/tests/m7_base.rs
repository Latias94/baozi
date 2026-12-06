use std::collections::BTreeMap;

use baozi_model::ModelBudget;
use baozi_model::csg::CsgControl;
use baozi_model::recipe::metadata::ValueDimension;
use baozi_model::recipe::text::{
    NullResolver, TextParseBudget, check_recipe_bzi, format_source_bzi, summarize_bzi_params,
};
use baozi_model::recipe::{ParamKind, ParamValue, TemplateBudget};

const PORTABLE_BRACKET_BZI: &str = include_str!("fixtures/portable_v1_bracket.bzi");

#[test]
fn portable_v1_bracket_fixture_is_formatted_valid_and_parametric() {
    let budget = ModelBudget::default();
    let text_budget = TextParseBudget::for_model(&budget);
    let template_budget = TemplateBudget::default();

    let formatted = format_source_bzi(PORTABLE_BRACKET_BZI, &budget, &text_budget).unwrap();
    assert_eq!(
        formatted, PORTABLE_BRACKET_BZI,
        "portable_v1_bracket.bzi must stay canonically formatted"
    );

    let report = check_recipe_bzi(
        PORTABLE_BRACKET_BZI,
        &BTreeMap::new(),
        &budget,
        &text_budget,
        &template_budget,
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.passed(), "{report:#?}");
    assert!(report.diagnostics.is_empty(), "{report:#?}");
    assert!(report.lowered_digest.is_some());
    assert_eq!(report.stats.usage.csg_ops, 0);

    let params = summarize_bzi_params(
        PORTABLE_BRACKET_BZI,
        &BTreeMap::new(),
        &budget,
        &text_budget,
        &template_budget,
        CsgControl::default(),
    );
    let names: Vec<_> = params.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["bolt_count", "has_brace", "tilt", "width"]);
    let width = params.iter().find(|entry| entry.name == "width").unwrap();
    assert_eq!(width.kind, ParamKind::Float);
    assert_eq!(width.dimension, ValueDimension::LengthMeters);
    assert_eq!(width.default_value, Some(ParamValue::Float(0.12)));
    assert_eq!(width.effective_value, Some(ParamValue::Float(0.12)));
    assert_eq!(width.min, Some(0.08));
    assert_eq!(width.max, Some(0.2));

    let mut overrides = BTreeMap::new();
    overrides.insert("bolt_count".into(), ParamValue::Uint(6));
    overrides.insert("width".into(), ParamValue::Float(0.15));
    let overridden_report = check_recipe_bzi(
        PORTABLE_BRACKET_BZI,
        &overrides,
        &budget,
        &text_budget,
        &template_budget,
        CsgControl::default(),
        &NullResolver,
    );
    assert!(overridden_report.passed());
    assert_ne!(overridden_report.lowered_digest, report.lowered_digest);

    let overridden_params = summarize_bzi_params(
        PORTABLE_BRACKET_BZI,
        &overrides,
        &budget,
        &text_budget,
        &template_budget,
        CsgControl::default(),
    );
    let bolts = overridden_params
        .iter()
        .find(|entry| entry.name == "bolt_count")
        .unwrap();
    assert_eq!(bolts.override_value, Some(ParamValue::Uint(6)));
    assert_eq!(bolts.effective_value, Some(ParamValue::Uint(6)));
}

#[test]
fn check_report_passed_never_hides_dropped_errors_and_summary_falls_back() {
    let budget = ModelBudget::default();
    let mut text_budget = TextParseBudget::for_model(&budget);
    text_budget.max_diagnostics = 0;
    let template_budget = TemplateBudget::default();
    let broken = "bzi 1\nparam width: length = 120mm\nbody = box(width, 10mm, unknown_var)\n";

    let report = check_recipe_bzi(
        broken,
        &BTreeMap::new(),
        &budget,
        &text_budget,
        &template_budget,
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.diagnostics.is_empty());
    assert!(!report.passed(), "dropped errors must fail passed()");

    let params = summarize_bzi_params(
        broken,
        &BTreeMap::new(),
        &budget,
        &text_budget,
        &template_budget,
        CsgControl::default(),
    );
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name, "width");
    assert_eq!(params[0].dimension, ValueDimension::LengthMeters);
    assert_eq!(params[0].effective_value, None);
}
