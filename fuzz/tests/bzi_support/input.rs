use std::borrow::Cow;

use baozi::model::ModelBudget;
use baozi::model::recipe::TemplateBudget;
use baozi::model::recipe::text::TextParseBudget;

pub(super) fn source(bytes: &[u8]) -> Option<Cow<'_, str>> {
    if bytes.len() > 16 * 1024 {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.starts_with("bzi")
        && !text.starts_with('\u{feff}')
        && bytes.first().is_some_and(|byte| byte & 1 == 0)
    {
        Some(Cow::Owned(format!("bzi 1\n{text}")))
    } else {
        Some(Cow::Borrowed(text))
    }
}

pub(super) fn budgets() -> (ModelBudget, TextParseBudget, TemplateBudget) {
    let model = ModelBudget {
        max_recipe_bytes: 96 * 1024,
        max_memory_bytes: 32 * 1024 * 1024,
        max_triangles: 8192,
        ..ModelBudget::default()
    };
    let text = TextParseBudget {
        max_tokens: 8192,
        max_nesting_depth: 24,
        max_fn_calls: 64,
        max_part_instantiations: 32,
        max_total_loop_iterations: 64,
        max_eval_steps: 8192,
        max_diagnostics: 24,
        ..TextParseBudget::for_model(&model)
    };
    let template = TemplateBudget::default()
        .with_max_expanded_bytes(96 * 1024)
        .with_max_eval_steps(8192);
    (model, text, template)
}
