use baozi_model::recipe::text::{
    ParsedBziRecipe, TextError, TextParseBudget, format_source_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{NodeDef, TemplateBudget};
use baozi_model::{ModelBudget, ModelErrorKind};

fn parse(source: &str, templates: &TemplateBudget) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        templates,
    )
}

fn format(source: &str) -> String {
    format_source_bzi(source, &ModelBudget::default(), &TextParseBudget::default()).unwrap()
}

#[test]
fn legacy_expression_budget_uses_the_rewritten_bytes() {
    let frozen = format!(
        "$({}1+# {}\n2{})",
        " ".repeat(32),
        "x".repeat(300),
        " ".repeat(32)
    );
    let source = format!("bzi 1\nleaf = box({frozen},1,1)");
    let formatted = format(&source);
    assert!(formatted.contains(&frozen));
    let limits = TemplateBudget::default().with_max_expr_bytes(4);
    for input in [&source, &formatted] {
        let parsed = parse(input, &limits).unwrap();
        let NodeDef::Box { size } = parsed.recipe().defs["leaf"] else {
            panic!("expected box");
        };
        assert_eq!(size, [3.0, 1.0, 1.0]);
    }

    let expanded = "bzi 1\nleaf = box($(1mm),1,1)";
    let error = parse(expanded, &limits).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
    let span = error.span.unwrap();
    assert_eq!(&expanded[span.start..span.end], "$(1mm)");
}

#[test]
fn legacy_builtin_call_can_cross_lines_with_a_same_named_loop_variable() {
    let source = "bzi 1\nfor max in 1..2 {\n\
                  leaf = box($(max # call\n(2,$max) + max),1,1)\n}";
    let parsed = parse(source, &TemplateBudget::default()).unwrap();
    let NodeDef::Box { size } = parsed.recipe().defs["leaf"] else {
        panic!("expected box");
    };
    assert_eq!(size, [3.0, 1.0, 1.0]);
}

#[test]
fn adjacent_placement_records_expand_in_order_and_keep_dotted_names() {
    let source = "bzi 1\nfor i in 1..2 { lug{i}2.a = box(1,1,1) }\n\
                  roots = [for i in 1..2 { {source:lug{i}2.a,name:left} \
                  {source:lug{i}2.a,name:middle} root {source:lug{i}2.a,name:right} }]";
    let formatted = format(source);
    assert!(formatted.contains("lug{i}2.a"));
    for input in [source, &formatted] {
        let parsed = parse(input, &TemplateBudget::default()).unwrap();
        let recipe = parsed.recipe();
        assert!(recipe.defs.contains_key("lug12.a"));
        let names: Vec<_> = recipe
            .roots
            .iter()
            .map(|root| root.name.as_deref())
            .collect();
        assert_eq!(names, [Some("left"), Some("middle"), Some("right")]);
        assert!(
            recipe
                .roots
                .iter()
                .all(|root| root.source.as_deref() == Some("lug12.a"))
        );
    }
}
