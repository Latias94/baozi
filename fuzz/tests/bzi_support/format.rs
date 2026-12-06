use baozi::model::ModelErrorKind;
use baozi::model::recipe::ParamValue;
use baozi::model::recipe::text::{format_source_bzi, parse_recipe_bzi};

#[path = "input.rs"]
mod input;

pub fn run(bytes: &[u8]) -> Option<String> {
    let source = input::source(bytes)?;
    let (model, text, template) = input::budgets();
    let formatted = format_source_bzi(&source, &model, &text).ok()?;
    assert_eq!(
        format_source_bzi(&formatted, &model, &text).unwrap(),
        formatted
    );
    let before = parse_recipe_bzi(&source, &model, &text, &template);
    let after = parse_recipe_bzi(&formatted, &model, &text, &template);
    match (before, after) {
        (Ok(before), Ok(after)) => {
            assert_eq!(before.recipe().defs.len(), after.recipe().defs.len());
            if before.recipe().defs.keys().eq(after.recipe().defs.keys()) {
                assert_eq!(before.template_json, after.template_json);
                assert_eq!(
                    before.recipe().digest().unwrap(),
                    after.recipe().digest().unwrap()
                );
            }
            assert_eq!(before.param_overrides, after.param_overrides);
            assert_eq!(
                before.resolved.resolved_params,
                after.resolved.resolved_params
            );
            for (name, value) in before.param_overrides {
                if let ParamValue::Float(value) = value {
                    let ParamValue::Float(round_trip) = after.param_overrides[&name] else {
                        panic!("float override changed kind");
                    };
                    assert_eq!(value.to_bits(), round_trip.to_bits());
                }
            }
        }
        (Err(error), _) | (_, Err(error)) if error.error.kind == ModelErrorKind::BudgetExceeded => {
        }
        (Err(before), Err(after)) => assert_eq!(before.error.kind, after.error.kind),
        (before, after) => panic!("formatting changed parse success: {before:?} -> {after:?}"),
    }
    Some(formatted)
}
