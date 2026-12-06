use std::collections::BTreeMap;

use baozi::model::csg::CsgControl;
use baozi::model::recipe::text::{NullResolver, TextCheckReport, check_recipe_bzi};

#[path = "input.rs"]
mod input;

pub fn run(bytes: &[u8]) -> Option<TextCheckReport> {
    let source = input::source(bytes)?;
    let (model, text, template) = input::budgets();
    let report = check_recipe_bzi(
        &source,
        &BTreeMap::new(),
        &model,
        &text,
        &template,
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.diagnostics.len() <= text.max_diagnostics);
    Some(report)
}
