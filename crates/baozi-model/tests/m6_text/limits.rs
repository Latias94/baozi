use super::*;

#[test]
fn lowered_json_budget_stops_expansion_before_later_invalid_entries() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget {
        max_lowered_json_bytes: 96,
        ..TextParseBudget::for_model(&budget)
    };
    for (source, later_error) in [
        (
            "bzi 1\nfor i in 0..256 { part_{i} = box(1,1,1) }\npart_255 = box(1,1,1)",
            ModelErrorKind::DuplicateName,
        ),
        (
            "bzi 1\nroots [for i in 0..256 {{source: part, name: child_{i}}}, invalid {source: part}]",
            ModelErrorKind::InvalidRecipe,
        ),
    ] {
        assert_eq!(parse_error(source).error.kind, later_error);
        let error =
            parse_recipe_bzi(source, &budget, &limits, &TemplateBudget::default()).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
        assert!(error.error.message.contains("lowered JSON bytes"));
        assert_eq!(error.loop_iterations, [1]);
    }
}

#[test]
fn bounded_canonical_json_checks_output_larger_than_the_lowered_document() {
    let lowered = r#"{"schema_version":1,"up_axis":"pos_z"}"#;
    let budget = ModelBudget {
        max_recipe_bytes: lowered.len(),
        ..ModelBudget::default()
    };
    let parsed = parse_recipe_bzi(
        "bzi 1",
        &budget,
        &TextParseBudget::for_model(&budget),
        &TemplateBudget::default(),
    )
    .unwrap();
    assert_eq!(parsed.template_json, lowered);
    assert_eq!(
        parsed
            .recipe()
            .to_canonical_json_bounded(&budget)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    assert_eq!(
        parsed
            .recipe()
            .to_canonical_json_bounded(&ModelBudget::default())
            .unwrap(),
        parsed.recipe().to_canonical_json().unwrap()
    );
}

#[test]
fn text_and_lowered_json_depths_are_bounded_on_the_normal_stack() {
    let nested = format!("bzi 1\nname = {}0{}", "[".repeat(255), "]".repeat(255));
    assert_eq!(
        parse_error(&nested).error.kind,
        baozi_model::ModelErrorKind::BudgetExceeded
    );
    let nested = format!(
        "bzi 1\nleaf = tag_faces {{source: base, tag: part, selector: {}all{}}}",
        "{not:".repeat(253),
        "}".repeat(253)
    );
    assert_eq!(
        parse_error(&nested).error.kind,
        baozi_model::ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn simultaneously_live_source_and_expanded_buffers_use_one_memory_budget() {
    let source = "bzi 1\nfor i in 0..16 { leaf_{i} = box(1,1,1) | mirror(x) }";
    let budget = ModelBudget {
        max_memory_bytes: 512 * 1024,
        ..ModelBudget::default()
    };
    let limits = TextParseBudget::for_model(&budget);
    let run = |text: &str| parse_recipe_bzi(text, &budget, &limits, &TemplateBudget::default());
    assert!(run(source).is_ok());
    let padded = format!("#{}\n{source}", "x".repeat(budget.max_memory_bytes - 4096));
    assert!(padded.len() < budget.max_memory_bytes);
    let error = run(&padded).unwrap_err();
    assert_eq!(
        error.error.kind,
        baozi_model::ModelErrorKind::BudgetExceeded
    );
    assert!(error.error.message.contains("memory"));
}

#[test]
fn deeply_nested_empty_loops_fit_on_the_normal_stack() {
    let mut source = String::from("bzi 1\n");
    for i in 0..250 {
        use std::fmt::Write;
        write!(&mut source, "for v{i} in 0..1 {{").unwrap();
    }
    source.push_str(&"}".repeat(250));
    parse(&source);
}

#[test]
fn value_keywords_and_expression_rewriting_keep_lexical_boundaries() {
    for source in [
        "bzi 1\nleaf = box($(1m.5),1,1)",
        "bzi 1\nleaf = box($(1e0.5),1,1)",
        "bzi 1\nscan = external_part(\"asset\") | condition_external {steps:[true {}]}",
    ] {
        assert_eq!(
            parse_error(source).error.kind,
            baozi_model::ModelErrorKind::InvalidRecipe
        );
    }

    let source = r#"bzi 1
        leaf = box({"$expr":"missing + 1"},1,1)"#;
    let error = parse_error(source);
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], r#""missing + 1""#);
    assert_eq!(error.path.last(), Some(&PathSegment::Key("$expr".into())));
}

#[test]
fn adjacent_expression_operands_cannot_merge_after_rewriting() {
    for (expression, offending) in [("1$i", "$i"), ("$i$j", "$j"), ("1$e2", "$e2")] {
        let source = format!(
            "bzi 1\nfor i in 1..2 {{ for j in 2..3 {{ leaf = box($({expression}),1,1) }} }}"
        );
        let error = parse_error(&source);
        assert_eq!(error.error.kind, baozi_model::ModelErrorKind::InvalidRecipe);
        assert_eq!(error.loop_iterations, [1, 2]);
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], offending);
    }
}
