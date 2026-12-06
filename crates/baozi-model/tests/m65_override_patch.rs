use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::{
    TextParseBudget, parse_recipe_bzi, parse_recipe_bzi_with_params, patch_bzi_overrides,
    patch_bzi_overrides_with_ledger,
};
use baozi_model::recipe::{ParamValue, TemplateBudget};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

fn patch(source: &str, values: &BTreeMap<String, ParamValue>) -> String {
    patch_bzi_overrides(
        source,
        values,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap()
}

fn same_values(left: &BTreeMap<String, ParamValue>, right: &BTreeMap<String, ParamValue>) {
    assert_eq!(left, right);
    for (name, value) in left {
        if let ParamValue::Float(value) = value {
            let ParamValue::Float(other) = right[name] else {
                panic!("lost float variant");
            };
            assert_eq!(value.to_bits(), other.to_bits(), "{name}");
        }
    }
}

fn verify_readback(source: &str, explicit: &BTreeMap<String, ParamValue>, patched: &str) {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let before = parse_recipe_bzi_with_params(source, explicit, &budget, &limits, &templates)
        .unwrap_or_else(|error| panic!("{error}\n{source}"));
    let after = parse_recipe_bzi(patched, &budget, &limits, &templates)
        .unwrap_or_else(|error| panic!("{error}\n{patched}"));
    same_values(explicit, &after.param_overrides);
    same_values(
        &before.resolved.resolved_params,
        &after.resolved.resolved_params,
    );
    assert_eq!(
        before.recipe().digest().unwrap(),
        after.recipe().digest().unwrap()
    );
    assert_eq!(patch(patched, explicit), patched);
}

#[test]
fn preserves_authored_bytes_and_adds_sorted_overrides_after_eof_comment() {
    let source = "\u{feff}bzi 1\r\nparam n:uint=1\r\nparam bolt_count:uint=6\r\n\
                  param with_boss:bool=true\r\n\
                  fn enabled(n:uint)->bool { n > 1 }\r\n\
                  part bolt()->shape { box(1m,1m,1m) }\r\n\
                  assert enabled(n)\r\n\
                  if with_boss { body=bolt() } else { for i in 0..n { item{i}=bolt() } }\r\n\
                  override n = uint( # keep\r\n 1) # after\r\n// eof";
    let values = BTreeMap::from([
        ("n".into(), ParamValue::Uint(8)),
        ("bolt_count".into(), ParamValue::Uint(8)),
        ("with_boss".into(), ParamValue::Bool(false)),
    ]);
    assert!(
        parse_recipe_bzi(
            source,
            &ModelBudget::default(),
            &TextParseBudget::default(),
            &TemplateBudget::default()
        )
        .is_err()
    );
    let patched = patch(source, &values);
    assert_eq!(
        patched,
        source.replace("\r\n 1)", "\r\n 8)")
            + "\r\noverride bolt_count = uint(8)\r\noverride with_boss = false\r\n"
    );
    verify_readback(source, &values, &patched);
}

#[test]
fn exact_unit_candidates_fall_back_without_losing_a_float_bit() {
    let source = r#"bzi 1
param metric: length = 1mm
param base: length = 1m
param tiny: length = 1in
param negative: angle = 1rad
param zero: float = 1.0
param scalar: float = 1.0
param "label" : string = "x"
param signed:int = 0
override tiny=1mm
override negative=float( # keep after head
 1 # keep after value
)
"#;
    let values = BTreeMap::from([
        ("metric".into(), ParamValue::Float(0.0199)),
        ("base".into(), ParamValue::Float(0.0199)),
        ("tiny".into(), ParamValue::Float(5e-324)),
        ("negative".into(), ParamValue::Float(-5e-324)),
        ("zero".into(), ParamValue::Float(-0.0)),
        ("scalar".into(), ParamValue::Float(19.9)),
        (
            "label".into(),
            ParamValue::String("quote:\" /\\\n雪 {literal}".into()),
        ),
        ("signed".into(), ParamValue::Int(i64::MIN)),
    ]);
    let patched = patch(source, &values);
    assert!(patched.contains("override metric = 19.9mm\n"), "{patched}");
    assert!(patched.contains("override base = 0.0199m\n"));
    assert!(patched.contains("override tiny=float(5e-324)\n"));
    assert!(
        patched
            .contains("override negative=float( # keep after head\n -5e-324 # keep after value\n)")
    );
    assert!(patched.contains("override zero = float(-0.0)\n"));
    verify_readback(source, &values, &patched);
}

#[test]
fn finite_bit_patterns_round_trip_across_all_declared_units() {
    let source = "bzi 1\nparam mm:length=1mm\nparam cm:length=1cm\nparam inches:length=1in\n\
                  param radians:angle=1rad\nparam degrees:angle=1deg\nparam scalar:float=0.";
    let mut bits = 0x56b2_85ba_f633_b6a1u64;
    let floats = [
        -0.0,
        f64::MIN_POSITIVE,
        f64::MAX,
        f64::MIN,
        f64::from_bits(1),
        -f64::from_bits(1),
    ]
    .into_iter()
    .chain((0..64).map(|_| {
        bits = bits.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        f64::from_bits(bits)
    }));
    for value in floats.filter(|number| number.is_finite()) {
        let values = ["mm", "cm", "inches", "radians", "degrees", "scalar"]
            .into_iter()
            .map(|name| (name.to_owned(), ParamValue::Float(value)))
            .collect();
        let patched = patch(source, &values);
        verify_readback(source, &values, &patched);
    }
}

#[test]
fn constructor_changes_preserve_comments_and_statement_terminators() {
    let source = "bzi 1\nparam n:uint=1\nparam d:length=1mm\n\
                  override n = 1; override d = float # head\n(1 # tail\n);";
    let values = BTreeMap::from([
        ("n".into(), ParamValue::Uint(8)),
        ("d".into(), ParamValue::Float(0.0199)),
    ]);
    let patched = patch(source, &values);
    assert_eq!(
        patched,
        "bzi 1\nparam n:uint=1\nparam d:length=1mm\n\
         override n = uint(8); override d =  # head\n(19.9mm # tail\n);"
    );
    verify_readback(source, &values, &patched);
}

#[test]
fn five_byte_header_and_missing_embedded_key() {
    assert_eq!(patch("bzi 1", &BTreeMap::new()), "bzi 1");
    let error = patch_bzi_overrides(
        "bzi 1\nparam k:int=0\noverride k=1",
        &BTreeMap::new(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("missing from the explicit override map"),
        "{error}"
    );
}

#[test]
fn ledger_retains_input_and_output_charges_and_obeys_remaining_budget() {
    let budget = ModelBudget::default();
    let mut ledger = ModelLedger::new(&budget);
    let limits = TextParseBudget::default();
    let values = BTreeMap::new();
    let call = |ledger: &mut ModelLedger| {
        patch_bzi_overrides_with_ledger(
            "bzi 1",
            &values,
            ledger,
            &limits,
            &TemplateBudget::default(),
            CsgControl::default(),
        )
    };
    for _ in 0..2 {
        let before = ledger.usage().memory_bytes;
        assert_eq!(call(&mut ledger).unwrap(), "bzi 1");
        assert!(ledger.usage().memory_bytes >= before + 10);
    }
    ledger
        .charge_memory(budget.max_memory_bytes - ledger.usage().memory_bytes - 4)
        .unwrap();
    assert_eq!(
        call(&mut ledger).unwrap_err().error.kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn growing_override_before_parts_preserves_exact_recipe_digest() {
    let source = r#"bzi 1
param bolt_count: uint = 6 [3..12]
override bolt_count = 6
part hole(i: uint, n: uint) -> shape {
    let a = 360deg * i / n
    cylinder(3mm, 20mm, 24) | translate(30mm * cos(a), 0, 30mm * sin(a))
}
plate = cylinder(45mm, 10mm, 48)
flange = plate | difference(for i in 0..bolt_count { hole(i, bolt_count) })
root { source: flange }
"#;
    let values = BTreeMap::from([("bolt_count".into(), ParamValue::Uint(8))]);
    let patched = patch(source, &values);
    assert!(
        patched.contains("override bolt_count = uint(8)"),
        "{patched}"
    );
    verify_readback(source, &values, &patched);
}
