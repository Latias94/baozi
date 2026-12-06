use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextError, TextParseBudget,
    parse_recipe_bzi_with_params_and_ledger, patch_bzi_overrides_with_ledger,
};
use baozi_model::recipe::{ParamValue, TemplateBudget};
use baozi_model::{ModelBudget, ModelLedger};

use crate::{RecipeRevision, SessionControl, SessionError, SessionErrorKind};

use super::{digest_recipe_json, invalid_model, params::same_values};

/// Accounts for BZI expansion and checkout within one edit or build.
#[derive(Debug)]
pub(crate) struct BziBudget {
    ledger: ModelLedger,
    limits: TextParseBudget,
}

impl BziBudget {
    pub(crate) fn new(model: &ModelBudget) -> Self {
        Self {
            ledger: ModelLedger::new(model),
            limits: TextParseBudget::for_model(model),
        }
    }

    pub(crate) fn expand(
        &mut self,
        source: &str,
        overrides: &BTreeMap<String, ParamValue>,
        templates: &TemplateBudget,
        control: CsgControl<'_>,
    ) -> Result<ParsedBziRecipe, SessionError> {
        let (parsed, stats) = parse_recipe_bzi_with_params_and_ledger(
            source,
            overrides,
            &mut self.ledger,
            &self.limits,
            templates,
            control,
            &NullResolver,
        )
        .map_err(invalid_text)?;
        for (name, value) in &parsed.param_overrides {
            let kind = parsed.resolved.resolved_params[name].kind();
            if value.kind() != kind {
                return Err(SessionError::new(
                    SessionErrorKind::InvalidRecipe,
                    format!("BZI override {name:?} requires an explicit {kind:?} value"),
                ));
            }
        }
        self.limits.max_eval_steps = self
            .limits
            .max_eval_steps
            .min(templates.max_eval_steps)
            .saturating_sub(stats.eval_steps);
        self.limits.max_part_instantiations = self
            .limits
            .max_part_instantiations
            .saturating_sub(stats.part_instantiations);
        self.limits.max_fn_calls = self.limits.max_fn_calls.saturating_sub(stats.fn_calls);
        self.limits.max_total_loop_iterations = self
            .limits
            .max_total_loop_iterations
            .saturating_sub(stats.loop_iterations);
        Ok(parsed)
    }

    pub(super) fn checkout(
        &mut self,
        revision: &RecipeRevision,
        source: &str,
        templates: &TemplateBudget,
        max_artifact_bytes: usize,
        control: CsgControl<'_>,
    ) -> Result<Vec<u8>, SessionError> {
        let mut limits = self.limits.clone();
        limits.max_formatted_bytes = limits.max_formatted_bytes.min(max_artifact_bytes);
        let text = patch_bzi_overrides_with_ledger(
            source,
            &revision.param_overrides,
            &mut self.ledger,
            &limits,
            templates,
            control,
        )
        .map_err(invalid_text)?;
        let parsed = self.expand(&text, &BTreeMap::new(), templates, control)?;
        let canonical = parsed.recipe().to_canonical_json().map_err(invalid_model)?;
        if !same_values(&parsed.param_overrides, &revision.param_overrides)
            || !same_values(&parsed.resolved.resolved_params, &revision.resolved_params)
            || digest_recipe_json(&canonical) != revision.recipe_digest
        {
            return Err(crate::error::corrupt(
                "BZI checkout disagrees with the committed template or recipe digest",
            ));
        }
        Ok(text.into_bytes())
    }
}

pub(crate) fn bzi_control(control: &SessionControl) -> CsgControl<'_> {
    CsgControl {
        cancel: Some(&control.cancellation),
        deadline: None,
    }
}

fn invalid_text(error: TextError) -> SessionError {
    let message = error.to_string();
    let mut failure = invalid_model(error.into_model_error());
    failure.message = message;
    failure
}
