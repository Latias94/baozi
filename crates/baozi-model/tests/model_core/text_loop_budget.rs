//! Boundary coverage for legacy and opt-in BZI loop expansion ceilings.

use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    EXTENDED_MAX_TOTAL_LOOP_ITERATIONS, MAX_LOOP_ITERATIONS, MAX_TOTAL_LOOP_ITERATIONS,
    NullResolver, TextError, TextParseBudget, parse_recipe_bzi_with_params_and_ledger,
};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

const _: [(); MAX_TOTAL_LOOP_ITERATIONS] = [(); 4_096];
const _: [(); MAX_LOOP_ITERATIONS] = [(); 256];
const _: [(); EXTENDED_MAX_TOTAL_LOOP_ITERATIONS] = [(); 32_768];

fn count_iterations(
    source: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> Result<usize, TextError> {
    let (_, stats) = parse_recipe_bzi_with_params_and_ledger(
        source,
        &BTreeMap::new(),
        &mut ModelLedger::new(budget),
        limits,
        &TemplateBudget::default(),
        CsgControl::default(),
        &NullResolver,
    )?;
    Ok(stats.loop_iterations)
}

fn assert_budget_error(error: TextError, resource: &str) {
    assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded, "{error}");
    assert!(error.error.message.contains(resource), "{error}");
}

#[test]
fn default_and_for_model_keep_the_legacy_ceiling_after_field_mutation() {
    let budget = ModelBudget::default();
    let source = "bzi 1\nfor x in 0..256 { for y in 0..15 {} }";
    let overflow = format!("{source}\nfor extra in 0..1 {{}}");
    for mut limits in [
        TextParseBudget::default(),
        TextParseBudget::for_model(&budget),
    ] {
        assert_eq!(limits.total_loop_iterations_cap(), 4_096);
        assert_eq!(limits.max_total_loop_iterations, 4_096);
        for requested in [4_096, usize::MAX] {
            limits.max_total_loop_iterations = requested;
            assert_eq!(count_iterations(source, &budget, &limits).unwrap(), 4_096);
            assert_budget_error(
                count_iterations(&overflow, &budget, &limits).unwrap_err(),
                "total loop iterations",
            );
        }
    }
}

#[test]
fn explicit_opt_in_counts_nested_empty_loops_through_the_extended_ceiling() {
    let budget = ModelBudget::default();
    // Both the outer 256 and the inner 256 * 127 iterations are charged.
    let source = "bzi 1\nfor x in 0..256 { for y in 0..127 {} }";
    let overflow = format!("{source}\nfor extra in 0..1 {{}}");
    for mut limits in [
        TextParseBudget::extended_loop_budget(&budget),
        TextParseBudget::default().with_extended_loop_budget(32_768),
        TextParseBudget::default().with_extended_loop_budget(usize::MAX),
    ] {
        assert_eq!(limits.total_loop_iterations_cap(), 32_768);
        assert_eq!(limits.max_total_loop_iterations, 32_768);
        for requested in [32_768, usize::MAX] {
            limits.max_total_loop_iterations = requested;
            assert_eq!(count_iterations(source, &budget, &limits).unwrap(), 32_768);
            assert_budget_error(
                count_iterations(&overflow, &budget, &limits).unwrap_err(),
                "total loop iterations",
            );
        }
    }
}

#[test]
fn extended_budget_preserves_single_loop_work_and_evaluation_limits() {
    let budget = ModelBudget::default();
    let mut limits = TextParseBudget::extended_loop_budget(&budget);
    limits.max_loop_iterations = usize::MAX;
    let source = "bzi 1\nfor i in 0..256 {}";
    assert_eq!(count_iterations(source, &budget, &limits).unwrap(), 256);
    assert_budget_error(
        count_iterations("bzi 1\nfor i in 0..257 {}", &budget, &limits).unwrap_err(),
        "iterations in one loop",
    );
    let nested = "bzi 1\nfor x in 0..256 { for y in 0..31 {} }";
    let small_work_budget = budget.clone().with_max_triangles(0);
    assert_budget_error(
        count_iterations(nested, &small_work_budget, &limits).unwrap_err(),
        "work steps",
    );
    limits.max_eval_steps = 2;
    assert_budget_error(
        count_iterations(nested, &budget, &limits).unwrap_err(),
        "BZI evaluation steps",
    );
}
