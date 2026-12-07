use std::collections::BTreeMap;
use std::time::Instant;

use baozi_core::CancellationToken;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::text::{
    NullResolver, TextParseBudget, check_recipe_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{NodeDef, ParamValue, TemplateBudget};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::json;

#[test]
fn revolute_limit_parameters_match_literals_in_bzi_and_json() {
    assert_parameterized_limits(
        "revolute",
        "angle",
        "lower_deg",
        "upper_deg",
        "-45deg",
        "90deg",
    );
}

#[test]
fn prismatic_limit_parameters_match_literals_in_bzi_and_json() {
    assert_parameterized_limits(
        "prismatic",
        "length",
        "lower_m",
        "upper_m",
        "-250mm",
        "500mm",
    );
}

fn assert_parameterized_limits(
    kind: &str,
    dimension: &str,
    lower_key: &str,
    upper_key: &str,
    lower: &str,
    upper: &str,
) {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let source = |declarations: &str, lo: &str, hi: &str| {
        format!(
            r#"bzi 1
{declarations}
body = box(1m, 1m, 1m)
place {{
    source: body,
    children: [place {{
        source: body, name: link,
        joint: {{ name: motion, kind: {kind}, limits: {{ {lower_key}: {lo}, {upper_key}: {hi} }} }}
    }}]
}}
"#
        )
    };
    let literal = source("", lower, upper);
    let literal = parse_recipe_bzi(&literal, &budget, &limits, &templates).unwrap();
    let canonical = literal.recipe().to_canonical_json().unwrap();
    let template = source(
        &format!("param lo: {dimension} = {lower}\nparam hi: {dimension} = {upper}"),
        "$lo",
        "$hi",
    );
    let report = check_recipe_bzi(
        &template,
        &BTreeMap::new(),
        &budget,
        &limits,
        &templates,
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.passed(), "{kind}: {:?}", report.diagnostics);
    assert_eq!(
        report.lowered_digest,
        Some(literal.recipe().digest().unwrap())
    );
    let parsed = parse_recipe_bzi(&template, &budget, &limits, &templates).unwrap();
    assert_eq!(parsed.recipe().to_canonical_json().unwrap(), canonical);
    let document: serde_json::Value = serde_json::from_str(&parsed.template_json).unwrap();
    assert_eq!(
        document["roots"][0]["children"][0]["joint"]["limits"][lower_key],
        json!({"$param": "lo"})
    );
    let json =
        Recipe::from_json_with_params(parsed.template_json.as_bytes(), &BTreeMap::new(), &budget)
            .unwrap();
    assert_eq!(json.recipe.to_canonical_json().unwrap(), canonical);
}

#[test]
fn joint_limit_parameters_follow_the_resolved_json_kind() {
    let budget = ModelBudget::default();
    for (kind, lower, upper) in [
        ("revolute", "lower_deg", "upper_deg"),
        ("prismatic", "lower_m", "upper_m"),
    ] {
        let literal = json!({
            "schema_version": 1,
            "defs": {"body": {"op": "box", "size": [1, 1, 1]}},
            "roots": [{"source": "body", "children": [{
                "source": "body",
                "joint": {"name": "motion", "kind": kind, "limits": {(lower): -1.0, (upper): 2.0}}
            }]}]
        });
        let literal = serde_json::to_vec(&literal).unwrap();
        let canonical = Recipe::from_json_bounded(&literal, &budget)
            .unwrap()
            .to_canonical_json()
            .unwrap();
        let overrides = BTreeMap::from([("motion".into(), ParamValue::String(kind.into()))]);
        let marker = r#""kind": {"$param": "motion"}"#;
        let limits =
            format!(r#""limits": {{"{lower}": {{"$param": "lo"}}, "{upper}": {{"$expr": "hi"}}}}"#);
        for fields in [format!("{marker},{limits}"), format!("{limits},{marker}")] {
            let source = format!(
                r#"{{
                    "schema_version": 1,
                    "params": {{
                        "motion": {{"type": "string", "default": "fixed"}},
                        "lo": {{"type": "float", "default": -1}},
                        "hi": {{"type": "float", "default": 2}}
                    }},
                    "defs": {{"body": {{"op": "box", "size": [1, 1, 1]}}}},
                    "roots": [{{"source": "body", "children": [{{
                        "source": "body",
                        "joint": {{"name": "motion", {fields}}}
                    }}]}}]
                }}"#
            );
            let templates = TemplateBudget::default()
                .with_max_substitutions(3)
                .with_max_expanded_bytes(literal.len());
            let resolve = |templates: &TemplateBudget| {
                Recipe::from_json_with_params_budgeted(
                    source.as_bytes(),
                    &overrides,
                    &budget,
                    templates,
                )
            };
            assert_eq!(
                resolve(&templates)
                    .unwrap()
                    .recipe
                    .to_canonical_json()
                    .unwrap(),
                canonical
            );
            assert_eq!(
                resolve(&templates.clone().with_max_substitutions(2))
                    .unwrap_err()
                    .kind,
                ModelErrorKind::BudgetExceeded
            );
            assert_eq!(
                resolve(&templates.with_max_expanded_bytes(literal.len() - 1))
                    .unwrap_err()
                    .kind,
                ModelErrorKind::BudgetExceeded
            );
        }
    }
}

#[test]
fn joint_limit_parameters_reject_incompatible_kinds_and_units() {
    let budget = ModelBudget::default();
    for (kind, lower, upper) in [
        ("fixed", "lower_deg", "upper_deg"),
        ("continuous", "lower_m", "upper_m"),
        ("revolute", "lower_m", "upper_m"),
        ("prismatic", "lower_deg", "upper_deg"),
    ] {
        let document = json!({
            "schema_version": 1,
            "params": {
                "lo": {"type": "float", "default": -1},
                "hi": {"type": "float", "default": 2}
            },
            "defs": {"body": {"op": "box", "size": [1, 1, 1]}},
            "roots": [{"source": "body", "children": [{
                "source": "body",
                "joint": {
                    "name": "motion",
                    "kind": kind,
                    "limits": {(lower): {"$param": "lo"}, (upper): {"$expr": "hi"}}
                }
            }]}]
        });
        let error = Recipe::from_json_with_params(
            &serde_json::to_vec(&document).unwrap(),
            &BTreeMap::new(),
            &budget,
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe, "{kind}");
        assert!(
            error.message.contains("template marker is forbidden"),
            "{error}"
        );
    }
}

fn compile(
    recipe: &Recipe,
    budget: &ModelBudget,
    control: CsgControl<'_>,
) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        control,
    )
}

fn collision_recipe() -> Recipe {
    Recipe::from_json_bounded(
        br#"{
            "schema_version": 1,
            "defs": {
                "body": {"op": "box", "size": [1, 1, 1]},
                "assembly": {"op": "group", "children": [{"source": "body", "collision": "body"}]}
            },
            "roots": [{"source": "body"}]
        }"#,
        &ModelBudget::default(),
    )
    .unwrap()
}

fn set_collision(recipe: &mut Recipe, collision: Option<&str>) {
    let NodeDef::Group { children } = recipe.defs.get_mut("assembly").unwrap() else {
        panic!("expected group definition")
    };
    children[0].collision = collision.map(str::to_owned);
}

#[test]
fn compile_charges_collision_graph_validation_only_once() {
    let recipe = collision_recipe();
    let mut visual_only = recipe.clone();
    set_collision(&mut visual_only, None);
    let budget = ModelBudget::default();
    let control = CsgControl::default();
    let baseline = compile(&visual_only, &budget, control).unwrap();
    let extra_json_bytes =
        recipe.to_canonical_json().unwrap().len() - visual_only.to_canonical_json().unwrap().len();
    // Both recipes emit the same scene. The unused group's collision reference
    // only adds canonical JSON bytes to the compilation ledger.
    let budget = ModelBudget {
        max_memory_bytes: baseline.stats.usage.memory_bytes + extra_json_bytes,
        ..budget
    };
    let compiled = compile(&recipe, &budget, control).unwrap();
    assert_eq!(compiled.stats.usage.memory_bytes, budget.max_memory_bytes);
    assert_eq!(compiled.recipe_digest, recipe.digest().unwrap());
}

#[test]
fn collision_references_remain_validated_by_compile_and_canonical_json() {
    let budget = ModelBudget::default();
    let control = CsgControl::default();
    for (collision, expected) in [
        ("missing", ModelErrorKind::UnknownReference),
        ("assembly", ModelErrorKind::CycleDetected),
    ] {
        let mut recipe = collision_recipe();
        set_collision(&mut recipe, Some(collision));
        assert_eq!(recipe.to_canonical_json().unwrap_err().kind, expected);
        assert_eq!(
            recipe.to_canonical_json_bounded(&budget).unwrap_err().kind,
            expected
        );
        assert_eq!(
            compile(&recipe, &budget, control).unwrap_err().kind,
            expected
        );
    }
}

#[test]
fn compiling_collision_references_honors_interruptions() {
    let recipe = collision_recipe();
    let budget = ModelBudget::default();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let control = CsgControl {
        cancel: Some(&cancel),
        ..CsgControl::default()
    };
    assert_eq!(
        compile(&recipe, &budget, control).unwrap_err().kind,
        ModelErrorKind::Cancelled
    );
    let control = CsgControl {
        deadline: Some(Instant::now()),
        ..CsgControl::default()
    };
    assert_eq!(
        compile(&recipe, &budget, control).unwrap_err().kind,
        ModelErrorKind::DeadlineExceeded
    );
}
