use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::{
    ParsedBziRecipe, SourceResolver, TextError, TextParseBudget, format_recipe_bzi_with_ledger,
    parse_recipe_bzi_with_params_and_ledger, patch_bzi_template_with_ledger,
    replay_recipe_bzi_with_ledger,
};
use baozi_model::recipe::{ParamKind, ParamValue, ResolvedRecipe, TemplateBudget, UpAxis};
use baozi_model::{ModelBudget, ModelLedger, Recipe};

use crate::{
    DiskRecipeDiagnostic, RecipeRevision, SessionBudget, SessionControl, SessionError,
    SessionErrorKind,
};

use super::{digest_recipe_json, invalid_model, params::same_values};

/// Accounts for recipe expansion and BZI checkout within one edit or build.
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

    pub(crate) fn for_session(budget: &SessionBudget) -> Self {
        Self {
            ledger: ModelLedger::new(&budget.model),
            limits: budget.text_parse_budget(),
        }
    }

    pub(crate) fn resolve_json(
        &mut self,
        source: &str,
        overrides: &BTreeMap<String, ParamValue>,
        templates: &TemplateBudget,
    ) -> Result<ResolvedRecipe, SessionError> {
        Recipe::from_json_with_params_and_ledger(
            source.as_bytes(),
            overrides,
            &mut self.ledger,
            templates,
        )
        .map_err(invalid_model)
    }

    pub(crate) fn expand(
        &mut self,
        source: &str,
        overrides: &BTreeMap<String, ParamValue>,
        default_up_axis: UpAxis,
        templates: &TemplateBudget,
        control: CsgControl<'_>,
        resolver: Option<&dyn SourceResolver>,
    ) -> Result<ParsedBziRecipe, SessionError> {
        let (parsed, stats) = if let Some(resolver) = resolver {
            parse_recipe_bzi_with_params_and_ledger(
                source,
                overrides,
                &mut self.ledger,
                &self.limits,
                templates,
                control,
                resolver,
            )
        } else {
            replay_recipe_bzi_with_ledger(
                source,
                overrides,
                default_up_axis,
                &mut self.ledger,
                &self.limits,
                templates,
                control,
            )
        }
        .map_err(|error| {
            let mut failure = invalid_text(error.clone());
            if failure.kind == SessionErrorKind::InvalidRecipe {
                let file = resolver
                    .and_then(SourceResolver::entry_id)
                    .unwrap_or("<recipe>");
                failure.bzi_diagnostic =
                    Some(Box::new(DiskRecipeDiagnostic::from_text_error(file, error)));
            }
            failure
        })?;
        for (name, value) in &parsed.param_overrides {
            let kind = parsed.resolved.resolved_params[name].kind();
            let compatible = value.kind() == kind
                || matches!((kind, value), (ParamKind::Uint, ParamValue::Int(n)) if *n >= 0);
            if !compatible {
                return Err(SessionError::new(
                    SessionErrorKind::InvalidRecipe,
                    format!("BZI override {name:?} requires an explicit {kind:?} value"),
                ));
            }
        }
        // The model reports the total after resolving legacy `$(...)` expressions.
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

    pub(crate) fn patch(
        &mut self,
        source: &str,
        overrides: &BTreeMap<String, ParamValue>,
        up_axis: UpAxis,
        templates: &TemplateBudget,
        control: CsgControl<'_>,
    ) -> Result<String, SessionError> {
        patch_bzi_template_with_ledger(
            source,
            overrides,
            up_axis,
            &mut self.ledger,
            &self.limits,
            templates,
            control,
        )
        .map_err(invalid_text)
    }

    pub(crate) fn format_expanded(
        &mut self,
        recipe: &Recipe,
        limits: &TextParseBudget,
        control: CsgControl<'_>,
    ) -> Result<String, SessionError> {
        format_recipe_bzi_with_ledger(
            recipe,
            &mut self.ledger,
            limits,
            &TemplateBudget::default(),
            control,
        )
        .map_err(invalid_text)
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
        let model = self.ledger.budget();
        if revision.recipe_canonical_json.len() > model.max_recipe_bytes {
            return Err(SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "canonical recipe exceeds byte budget",
            ));
        }
        let up_axis = revision.recipe(model)?.up_axis;
        let text = patch_bzi_template_with_ledger(
            source,
            &revision.param_overrides,
            up_axis,
            &mut self.ledger,
            &limits,
            templates,
            control,
        )
        .map_err(invalid_text)?;
        let parsed = self.expand(
            &text,
            &BTreeMap::new(),
            UpAxis::PosZ,
            templates,
            control,
            revision
                .bzi_modules
                .as_ref()
                .map(|modules| modules as &dyn SourceResolver),
        )?;
        let canonical = parsed
            .recipe()
            .canonical_json_with_ledger(&mut self.ledger)
            .map_err(invalid_model)?;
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
    CsgControl::new(Some(&control.cancellation), None)
}

fn invalid_text(error: TextError) -> SessionError {
    let message = error.to_string();
    let mut failure = invalid_model(error.into_model_error());
    failure.message = message;
    failure
}
