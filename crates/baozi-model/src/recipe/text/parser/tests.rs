use crate::budget::ModelBudget;

use super::*;
use crate::recipe::text::cst::{CstKind, Trivia};

fn parse(source: &str) -> CstDocument {
    parse_with(source, &TextParseBudget::default(), false).unwrap()
}

fn parse_with(
    source: &str,
    limits: &TextParseBudget,
    recover: bool,
) -> Result<CstDocument, TextError> {
    parse_document(
        source,
        &mut ModelLedger::new(&ModelBudget::default()),
        limits,
        CsgControl::default(),
        recover,
    )
}

#[test]
fn header_precedes_lexing_and_trivia_is_not_a_syntax_token() {
    let limits = TextParseBudget {
        max_tokens: 2,
        ..TextParseBudget::default()
    };
    let document = parse_with("\u{feff}\t // 初\r\n# next\nbzi 1", &limits, false).unwrap();
    assert!(document.statements.is_empty());
    assert_eq!(document.syntax_tokens().count(), 2);
    assert_eq!(document.lossless[0].kind, CstKind::Trivia(Trivia::Bom));
    assert!(parse("bzi 1").statements.is_empty());
    for recover in [false, true] {
        let error = parse_with("\u{feff}# bzi 1\r\nbzi 2 @ ? &", &limits, recover).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::UnsupportedSchemaVersion);
        assert_eq!(error.position.unwrap().line, 2);
    }
}

#[test]
fn params_requires_an_outer_record_and_recovers_at_the_next_statement() {
    let limits = TextParseBudget::default();
    for expression in ["{} + 1", "{}[0]"] {
        let source = format!("bzi 1\nparams {expression}\nroots []");
        let error = parse_with(&source, &limits, false).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::InvalidRecipe);
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], expression);
        assert_eq!(error.position.unwrap().line, 2);

        let document = parse_with(&source, &limits, true).unwrap();
        assert_eq!(document.errors, [error]);
        assert!(matches!(
            document.statements.as_slice(),
            [Item::Entry(Statement::Roots(_))]
        ));
    }
}

#[test]
fn interpolated_names_keep_the_plain_name_token_budget_and_lossless_pieces() {
    let plain = "bzi 1\nfor i in 1..2 { lug12.a = box(1,1,1) }";
    let count = parse(plain).syntax_tokens().count();
    let mut limits = TextParseBudget {
        max_tokens: count,
        ..TextParseBudget::default()
    };
    let source = "bzi 1\nfor i in 1..2 { lug{i}2.a{{x}} = box(1,1,1) }";
    let document = parse_with(source, &limits, false).unwrap();
    let [Item::For(repeat)] = document.statements.as_slice() else {
        panic!("expected loop");
    };
    let [Item::Entry(Statement::Define { name, .. })] = repeat.body.as_slice() else {
        panic!("expected interpolated definition");
    };
    assert_eq!(name.text(source), "lug{i}2.a{{x}}");
    let pieces: Vec<_> = document.lossless[document.token_range(name.span)]
        .iter()
        .map(|token| &source[token.span.start..token.span.end])
        .collect();
    assert_eq!(
        pieces,
        ["lug", "{", "i", "}", "2", ".", "a", "{", "{", "x", "}", "}"]
    );

    limits.max_tokens -= 1;
    for input in [plain, source] {
        let error = parse_with(input, &limits, false).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
        assert_eq!(error.span.unwrap().start, input.len() - 1);
    }
}

#[test]
fn lossless_frozen_ranges_ignore_quotes_and_comment_delimiters() {
    let source = "\u{feff} # 初\r\nbzi 1\r\n\
                  p = box($ # (ignored\r\n(1 + \")(\" // )ignored\n + (2)), 1, 1)\n\
                  override \"宽\" = float(-5e-324) # tail\r\n";
    let document = parse(source);
    let mut end = 0;
    for token in &document.lossless {
        assert_eq!(end, token.span.start);
        assert!(source.get(token.span.start..token.span.end).is_some());
        end = token.span.end;
    }
    assert_eq!(end, source.len());
    assert_eq!(document.statement_tokens.len(), 2);
    let frozen = &document.frozen[0];
    let bytes = &source[frozen.span.start..frozen.span.end];
    assert_eq!(bytes, "$ # (ignored\r\n(1 + \")(\" // )ignored\n + (2))");
    assert!(frozen.contains_newline);
    assert_eq!(document.token_range(frozen.span), frozen.tokens);
    let Item::Entry(Statement::Define { stages, .. }) = &document.statements[0] else {
        panic!("expected geometry definition");
    };
    let Form::Call(_, args) = &stages[0].kind else {
        panic!("expected box call");
    };
    let Form::Expr(range) = &args[0].kind else {
        panic!("expected legacy expression");
    };
    let interior: Vec<_> = document.tokens[range.clone()]
        .iter()
        .filter(|token| token.kind != Kind::Newline)
        .map(|token| token.text(source))
        .collect();
    assert_eq!(interior, ["1", "+", "\")(\"", "+", "(", "2", ")"]);
    let embedded = &document.overrides[0];
    assert_eq!(embedded.name.text(source), "\"宽\"");
    assert_eq!(
        &source[embedded.value.start..embedded.value.end],
        "float(-5e-324)"
    );
    assert_eq!(document.token_range(embedded.value), embedded.value_tokens);
    assert_eq!(document.token_range(embedded.statement), embedded.tokens);
    for (index, _) in source.char_indices() {
        assert_eq!(
            document.position(source, index),
            TextSpan::new(index, index).start_position(source),
        );
    }
}

#[test]
fn scientific_notation_and_longest_match_operators() {
    let source = "bzi 1\np = foo(5e-324, -1e-14deg - 2e+2m, !(1<=2 && 3>=4) || 5!=6)";
    let document = parse(source);
    let numbers: Vec<_> = document
        .syntax_tokens()
        .filter(|token| token.kind == Kind::Number)
        .map(|token| token.text(source))
        .collect();
    assert_eq!(
        numbers,
        [
            "1", "5e-324", "1e-14deg", "2e+2m", "1", "2", "3", "4", "5", "6"
        ]
    );
    for kind in [
        Kind::LessEqual,
        Kind::AndAnd,
        Kind::GreaterEqual,
        Kind::OrOr,
        Kind::NotEqual,
    ] {
        assert!(document.syntax_tokens().any(|token| token.kind == kind));
    }
    assert!(parse_with("bzi 1\np = 1 < 2 < 3", &TextParseBudget::default(), false).is_err());
    assert_eq!(parse("bzi 1\np = (1 < 2) == true").statements.len(), 1);
}

#[test]
fn named_rhs_continuations_and_contextual_keywords_have_no_symbol_dependency() {
    let source = "bzi 1\n\
                  name = a\nelse = box(1,1,1)\n\
                  param n: uint = 1\n[0..1]\n\
                  param \"x-y\"\n{type: string, default: z}\n\
                  params\n{}\n\
                  override n = uint\n(2)\n\
                  for i in 0..1 { part{i} = box\n(1,1,1) |\n a\n // note\n | b }\n\
                  for if in 1..2 { b = box([if,if,if]) }\n\
                  if n > 0{leaf}\n# comment\nelse{part_b}\n";
    let document = parse(source);
    assert_eq!(document.statements.len(), 9);
    assert!(matches!(
        &document.statements[0],
        Item::Entry(Statement::Name(_))
    ));
    let Item::Entry(Statement::Define { name, .. }) = &document.statements[1] else {
        panic!("expected `else` definition");
    };
    assert_eq!(name.text(source), "else");
    let Item::For(repeat) = &document.statements[6] else {
        panic!("expected loop");
    };
    let [Item::Entry(Statement::Define { name, stages })] = repeat.body.as_slice() else {
        panic!("expected interpolated definition");
    };
    assert_eq!(name.text(source), "part{i}");
    assert_eq!(stages.len(), 3);
    assert!(matches!(stages[0].kind, Form::Call(..)));
    let Item::If(conditional) = &document.statements[8] else {
        panic!("expected conditional");
    };
    assert!(matches!(
        conditional.yes.as_slice(),
        [Item::Entry(Statement::Expression(_))]
    ));
    assert!(matches!(
        conditional.no.as_slice(),
        [Item::Entry(Statement::Expression(_))]
    ));
}

#[test]
fn leading_continuations_keep_precedence_and_statement_boundaries() {
    let source = "bzi 1\n\
                  let enabled = a # keep the inline comment\n\
                  || b\n // keep the line comment\n && c\n\
                  a = box(1,1,1)\n | paint(all, mat)\n\
                  b = box(1,1,1)";
    let document = parse(source);
    let [
        Item::Entry(Statement::Let { value, .. }),
        Item::Entry(Statement::Define { name: a, stages }),
        Item::Entry(Statement::Define { name: b, .. }),
    ] = document.statements.as_slice()
    else {
        panic!("expected a let and two definitions");
    };
    assert!(matches!(
        &value.kind,
        Form::Binary(Kind::OrOr, _, rhs) if matches!(rhs.kind, Form::Binary(Kind::AndAnd, _, _))
    ));
    assert_eq!(a.text(source), "a");
    assert_eq!(b.text(source), "b");
    assert_eq!(stages.len(), 2);
}

#[test]
fn leading_binary_operators_explain_how_to_continue_an_expression() {
    for operator in ["*", "/", "%", "==", "!=", "<", "<=", ">", ">="] {
        let source = format!("bzi 1\nlet x = 1\n{operator} 2");
        let error = parse_with(&source, &TextParseBudget::default(), false).unwrap_err();
        assert!(
            error.error.message.starts_with("expected a BZI value"),
            "{error}"
        );
        assert!(error.error.message.contains("parentheses"), "{error}");
        assert!(error.error.message.contains("previous line"), "{error}");
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], operator);
    }
}

#[test]
fn splices_and_if_expressions_share_one_lookahead() {
    let source = "bzi 1\n\
                  p = box([if,if,if])\n\
                  n = [if c {1} else {2} + 3, if c {4}, if c { let x = 1; assert true; x, 2 }]\n\
                  q = difference(p, for i in -1..2 { p }, engine: exact)";
    let document = parse(source);
    let Item::Entry(Statement::Define { stages, .. }) = &document.statements[1] else {
        panic!("expected definition");
    };
    let Form::Array(items) = &stages[0].kind else {
        panic!("expected array");
    };
    assert!(matches!(
        items.as_slice(),
        [
            Item::Entry(Value { kind: Form::Binary(Kind::Plus, _, _), .. }),
            Item::If(_),
            Item::If(Conditional { yes, .. }),
        ] if matches!(yes.as_slice(), [Item::Let { .. }, Item::Assert { .. }, Item::Entry(_), Item::Entry(_)])
    ));
    let Item::Entry(Statement::Define { stages, .. }) = &document.statements[2] else {
        panic!("expected definition");
    };
    let Form::Call(_, args) = &stages[0].kind else {
        panic!("expected call");
    };
    assert!(
        matches!(&args[1].kind, Form::Array(items) if matches!(items.as_slice(), [Item::For(_)]))
    );
    assert!(matches!(&args[2].kind, Form::NamedArg(key, _) if key.text(source) == "engine"));
}

#[test]
fn blocks_have_explicit_ambiguous_newline_diagnostics() {
    let limits = TextParseBudget::default();
    for body in ["x\n-y", "x\n(y)"] {
        let source = format!("bzi 1\nfn f() -> int {{ {body} }}");
        let error = parse_with(&source, &limits, false).unwrap_err();
        assert!(error.error.message.contains("ambiguous new expression"));
    }
    for body in [
        "let x = 1\n(x + 1)",
        "assert true\n(-1)",
        "1;\n-2",
        "1,\n-2",
    ] {
        let source = format!("bzi 1\nfn f() -> int {{ {body} }}");
        assert_eq!(parse(&source).statements.len(), 1);
    }
    assert_eq!(
        parse("bzi 1\np = [if mirror { 10mm,\n-10mm }]")
            .statements
            .len(),
        1
    );
    for body in ["1 2", "f(1) {x: 2}", "{x: 1}\n(-2)"] {
        let source = format!("bzi 1\np = [for i in 0..1 {{ {body} }}]");
        assert!(parse_with(&source, &limits, false).is_err(), "{source}");
    }
}

#[test]
fn recovery_keeps_following_declarations_and_reports_utf8_positions() {
    let source = "bzi 1\nlet broken = ;\nparam saved: uint = 1\n\
                  @ # recover this line\n\
                  let other: = 0\n\
                  override saved = uint\n(2)\nroots []";
    let document = parse_with(source, &TextParseBudget::default(), true).unwrap();
    assert_eq!(document.errors.len(), 3);
    assert_eq!(document.statements.len(), 3);
    assert_eq!(document.overrides.len(), 1);
    assert_eq!(
        document
            .errors
            .iter()
            .map(|error| error.position.unwrap().line)
            .collect::<Vec<_>>(),
        [2, 4, 5],
    );
}

#[test]
fn iterative_values_reach_legacy_depth_and_fail_at_the_bound() {
    let prefix = "bzi 1\np = ";
    let source = format!("{prefix}{}0{}", "{x:".repeat(255), "}".repeat(255));
    assert_eq!(parse(&source).statements.len(), 1);
    let source = format!("{prefix}{}0{}", "[".repeat(256), "]".repeat(256));
    let error = parse_with(&source, &TextParseBudget::default(), false).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
}

#[test]
fn control_and_shared_memory_limits_apply_to_lossless_trivia() {
    let cancelled = baozi_core::CancellationToken::new();
    cancelled.cancel();
    let limits = TextParseBudget::default();
    let budget = ModelBudget::default();
    let error = parse_document(
        "bzi 1",
        &mut ModelLedger::new(&budget),
        &limits,
        CsgControl {
            cancel: Some(&cancelled),
            ..CsgControl::default()
        },
        true,
    )
    .unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::Cancelled);

    let small = ModelBudget {
        max_memory_bytes: 2048,
        ..budget
    };
    let mut ledger = ModelLedger::new(&small);
    let source = format!("bzi 1\n{}", "// trivia\n".repeat(256));
    let error =
        parse_document(&source, &mut ledger, &limits, CsgControl::default(), false).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded);
}

impl CstDocument {
    fn syntax_tokens(&self) -> impl Iterator<Item = &Token> {
        self.tokens
            .iter()
            .filter(|token| !matches!(token.kind, Kind::Eof | Kind::Newline))
    }
}
