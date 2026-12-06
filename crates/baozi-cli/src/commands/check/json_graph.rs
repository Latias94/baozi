use baozi::model::csg::CsgControl;
use baozi::model::recipe::TemplateBudget;
use baozi::model::recipe::text::{TextCheckReport, check_recipe_graph};
use baozi::model::{ModelBudget, ModelErrorKind, ModelLedger, Recipe};

use crate::sha256;

pub(super) fn check(
    bytes: &[u8],
    pairs: &[(String, String)],
    budget: &ModelBudget,
    templates: &TemplateBudget,
    control: CsgControl<'_>,
    diagnostic_limit: usize,
) -> TextCheckReport {
    let mut ledger = ModelLedger::new(budget);
    let checked = (|| {
        control.check()?;
        let resolved =
            Recipe::from_json_with_cli_params_and_ledger(bytes, pairs, &mut ledger, templates)?;
        let diagnostics = check_recipe_graph(&resolved.recipe, &mut ledger, control)?;
        control.check()?;
        let canonical = resolved.recipe.canonical_json_with_ledger(&mut ledger)?;
        Ok::<_, baozi::model::ModelError>((sha256::hex(canonical.as_bytes()), diagnostics))
    })();
    let mut report = match checked {
        Ok((digest, diagnostics)) => TextCheckReport {
            lowered_digest: Some(digest),
            diagnostics,
            ..TextCheckReport::default()
        },
        Err(error) => {
            let code = match error.kind {
                ModelErrorKind::BudgetExceeded => "json.budget_exceeded",
                ModelErrorKind::CycleDetected => "json.cycle_detected",
                ModelErrorKind::UnknownReference => "json.unknown_reference",
                _ => "json.invalid_recipe",
            };
            super::failure(code, error, diagnostic_limit)
        }
    };
    report.stats.usage = ledger.usage();
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_parse_graph_and_canonical_output_together() {
        let bytes = br#"{"schema_version":1,"name":"recipe","defs":{"body":{"op":"box","size":[1,1,1]}},"roots":[{"source":"body"}]}"#;
        let budget = ModelBudget::default();
        let templates = TemplateBudget::default();
        let control = CsgControl::default();
        let mut ledger = ModelLedger::new(&budget);
        let resolved =
            Recipe::from_json_with_cli_params_and_ledger(bytes, &[], &mut ledger, &templates)
                .unwrap();
        let parsed = ledger.usage();
        let canonical = resolved.recipe.to_canonical_json().unwrap();
        let exact_limit = parsed.recipe_bytes + canonical.len();

        let budget = ModelBudget {
            max_recipe_bytes: exact_limit,
            ..budget
        };
        let report = check(bytes, &[], &budget, &templates, control, 1);
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        assert_eq!(
            report.lowered_digest,
            Some(resolved.recipe.digest().unwrap())
        );
        assert_eq!(report.stats.usage.recipe_bytes, exact_limit);
        assert!(report.stats.usage.memory_bytes > parsed.memory_bytes + canonical.len());

        let tight_bytes = ModelBudget {
            max_recipe_bytes: exact_limit - 1,
            ..budget
        };
        let failed = check(bytes, &[], &tight_bytes, &templates, control, 1);
        assert_eq!(failed.diagnostics[0].code, "json.budget_exceeded");
        assert!(failed.lowered_digest.is_none());
        assert_eq!(failed.stats.usage.recipe_bytes, parsed.recipe_bytes);
        assert_eq!(
            failed.stats.usage.memory_bytes + canonical.len(),
            report.stats.usage.memory_bytes
        );

        let tight_memory = ModelBudget {
            max_memory_bytes: report.stats.usage.memory_bytes - 1,
            ..budget
        };
        let failed = check(bytes, &[], &tight_memory, &templates, control, 1);
        assert_eq!(failed.diagnostics[0].code, "json.budget_exceeded");
        assert!(failed.lowered_digest.is_none());
    }
}
