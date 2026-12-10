use super::{
    EXTENDED_MAX_TOTAL_LOOP_ITERATIONS, MAX_LOOP_ITERATIONS, MAX_TOTAL_LOOP_ITERATIONS,
    TextParseBudget,
};
use crate::budget::ModelBudget;

impl TextParseBudget {
    /// Uses the model's recipe byte limit as the default for each text and JSON stage.
    pub fn for_model(budget: &ModelBudget) -> Self {
        Self {
            max_source_bytes: budget.max_recipe_bytes,
            max_tokens: 262_144,
            max_nesting_depth: 256,
            max_pipe_stages: 64,
            max_loop_iterations: MAX_LOOP_ITERATIONS,
            max_total_loop_iterations: MAX_TOTAL_LOOP_ITERATIONS,
            max_lowered_json_bytes: budget.max_recipe_bytes,
            max_resolved_json_bytes: budget.max_recipe_bytes,
            max_formatted_bytes: budget.max_recipe_bytes,
            max_call_depth: 16,
            max_part_instantiations: 512,
            max_fn_calls: 4_096,
            max_eval_steps: super::super::params::DEFAULT_MAX_EVAL_STEPS,
            max_diagnostics: 256,
            max_def_name_bytes: 512,
            total_loop_iterations_cap: MAX_TOTAL_LOOP_ITERATIONS,
        }
    }

    /// Uses the model's text defaults and opts into the full extended total loop budget.
    pub fn extended_loop_budget(budget: &ModelBudget) -> Self {
        Self::for_model(budget).with_extended_loop_budget(EXTENDED_MAX_TOTAL_LOOP_ITERATIONS)
    }

    /// Opts into the extended ceiling and sets the requested total loop limit, capped at 32,768.
    #[must_use]
    pub fn with_extended_loop_budget(mut self, max_total_loop_iterations: usize) -> Self {
        self.total_loop_iterations_cap = EXTENDED_MAX_TOTAL_LOOP_ITERATIONS;
        self.max_total_loop_iterations =
            max_total_loop_iterations.min(self.total_loop_iterations_cap);
        self
    }

    /// Returns the active hard ceiling for total loop iterations.
    /// The default is 4,096, and explicit opt-in raises it to 32,768.
    pub fn total_loop_iterations_cap(&self) -> usize {
        self.total_loop_iterations_cap
    }

    pub(super) fn lowered_json_limit(&self, budget: &ModelBudget) -> usize {
        self.max_lowered_json_bytes.min(budget.max_recipe_bytes)
    }
}

impl Default for TextParseBudget {
    fn default() -> Self {
        Self::for_model(&ModelBudget::default())
    }
}
