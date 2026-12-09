use baozi::model::recipe::text::{
    ParsedBziRecipe, TextError, TextParseBudget, format_recipe_bzi, format_template_bzi,
    parse_recipe_bzi,
};
use baozi::model::recipe::{ParamValue, TemplateBudget};
use baozi::model::{ModelError, ModelErrorKind, Recipe};

use super::RECIPE_BUDGET;

pub(super) fn exercise_bzi(data: &[u8]) -> Option<Recipe> {
    let limits = text_limits();
    if data.len() > limits.max_source_bytes {
        return None;
    }
    let source = std::str::from_utf8(data).ok()?;
    let parsed = checked_parse(source, &limits).ok().or_else(|| {
        let header = "bzi 1\n";
        if source.trim_start().starts_with("bzi")
            || source.len() > limits.max_source_bytes - header.len()
        {
            return None;
        }
        let prefixed = format!("{header}{source}");
        checked_parse(&prefixed, &limits).ok()
    })?;
    exercise_resolved_with_limits(&parsed.resolved.recipe, &limits);
    if let Some(readback) = reparse(
        format_template_bzi(
            &parsed.template_json,
            &parsed.param_overrides,
            &RECIPE_BUDGET,
            &limits,
        ),
        &limits,
    ) {
        assert_eq!(readback.param_overrides, parsed.param_overrides);
        for (name, value) in &parsed.param_overrides {
            if let ParamValue::Float(expected) = value {
                let ParamValue::Float(actual) = readback.param_overrides[name] else {
                    panic!("float override changed type during BZI roundtrip");
                };
                assert_eq!(actual.to_bits(), expected.to_bits());
            }
        }
        assert_eq!(
            readback.resolved.had_template_markers,
            parsed.resolved.had_template_markers
        );
        assert_identity(readback.recipe(), parsed.recipe());
    }
    Some(parsed.resolved.recipe)
}

pub(super) fn exercise_resolved(recipe: &Recipe) {
    exercise_resolved_with_limits(recipe, &text_limits());
}

fn exercise_resolved_with_limits(recipe: &Recipe, limits: &TextParseBudget) {
    if let Some(readback) = reparse(format_recipe_bzi(recipe, &RECIPE_BUDGET, limits), limits) {
        assert_identity(readback.recipe(), recipe);
    }
}

fn assert_identity(actual: &Recipe, expected: &Recipe) {
    assert_eq!(
        actual.to_canonical_json().unwrap(),
        expected.to_canonical_json().unwrap()
    );
    assert_eq!(actual.digest().unwrap(), expected.digest().unwrap());
}

fn text_limits() -> TextParseBudget {
    let mut limits = TextParseBudget::for_model(&RECIPE_BUDGET);
    limits.max_tokens = 4_096;
    limits.max_nesting_depth = 48;
    limits.max_pipe_stages = 8;
    limits.max_loop_iterations = 16;
    limits.max_total_loop_iterations = 64;
    limits
}

fn parse(source: &str, limits: &TextParseBudget) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(source, &RECIPE_BUDGET, limits, &TemplateBudget::default())
}

fn checked_parse(source: &str, limits: &TextParseBudget) -> Result<ParsedBziRecipe, TextError> {
    let result = parse(source, limits);
    if let Err(error) = &result {
        assert_eq!(
            parse(source, limits).expect_err("BZI error must repeat"),
            *error
        );
        if let Some(span) = error.span {
            assert!(span.start <= span.end);
            assert!(source.is_char_boundary(span.start));
            assert!(source.is_char_boundary(span.end));
        }
    }
    result
}

fn reparse(
    formatted: Result<String, ModelError>,
    limits: &TextParseBudget,
) -> Option<ParsedBziRecipe> {
    match formatted {
        Ok(source) => Some(parse(&source, limits).expect("bounded formatter output must reparse")),
        Err(error) => {
            assert_eq!(error.kind, ModelErrorKind::BudgetExceeded, "{error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_eval_support_exercises_success_without_a_header_in_the_seed() {
        let seed = b"part = box(1, 2, 3)\nroot {source: part}";
        let recipe = exercise_bzi(seed).unwrap();
        assert_eq!(recipe.roots[0].source.as_deref(), Some("part"));
    }

    #[test]
    fn model_eval_support_checks_repeatable_utf8_error_spans() {
        let source = "\u{feff}bzi 1\r\nname = \"雪\"\r\npart = box(1, \"🚀";
        let err = checked_parse(source, &text_limits()).unwrap_err();
        let span = err.span.unwrap();
        assert_eq!(&source[span.start..span.end], "\"🚀");
        let pos = span.start_position(source).unwrap();
        assert_eq!((pos.line, pos.column), (3, 15));
    }
}
