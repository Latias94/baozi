use super::*;
use crate::budget::ModelBudget;
use crate::recipe::text::parser::parse_document;

fn phase_one(source: &str, parameters: BTreeMap<String, Ty>) -> Vec<(&'static str, Severity)> {
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let limits = TextParseBudget::default();
    let document = parse_document(source, &mut ledger, &limits, control, false).unwrap();
    let mut diagnostics = Diagnostics::new(source, limits.max_diagnostics);
    let program = Program {
        source: Cow::Borrowed(source),
        document,
        modules: Namespaces::default(),
    };
    analyze(
        &program,
        &parameters,
        &limits,
        &mut ledger,
        control,
        &mut diagnostics,
    )
    .unwrap();
    diagnostics
        .report
        .diagnostics
        .into_iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.severity))
        .collect()
}

#[test]
fn symbolic_checks_untaken_branches_without_reporting_arithmetic_domain_errors() {
    let diagnostics = phase_one(
        "bzi 1\nif false {\nlet invalid = 1m + 1\nlet never_evaluated = 1.0 / 0.0\n}\n",
        BTreeMap::new(),
    );
    assert!(diagnostics.contains(&("bzi.dimension_mismatch", Severity::Error)));
    assert!(diagnostics.contains(&("bzi.constant_condition", Severity::Warning)));
    assert!(
        !diagnostics
            .iter()
            .any(|(code, _)| *code == "bzi.math_domain_error")
    );
}

#[test]
fn signatures_reject_narrowing_and_constant_index_even_in_unused_functions() {
    let diagnostics = phase_one(
        "bzi 1\nfn narrow(v: [length]) -> [length; 3] { v }\nfn access(v: [int; 3]) -> int { v[1 + 2] }\n",
        BTreeMap::new(),
    );
    assert!(diagnostics.contains(&("bzi.type_mismatch", Severity::Error)));
    assert!(diagnostics.contains(&("bzi.index_out_of_bounds", Severity::Error)));
}

#[test]
fn call_cycles_are_checked_even_when_never_entered() {
    let diagnostics = phase_one(
        "bzi 1\nfn first() -> int { second() }\nfn second() -> int { first() }\n",
        BTreeMap::new(),
    );
    assert!(diagnostics.contains(&("bzi.recursive_call", Severity::Error)));
}

#[test]
fn sibling_branches_have_distinct_def_scopes() {
    let diagnostics = phase_one(
        "bzi 1\nif flag { item = box(1m, 1m, 1m) } else { item = box(2m, 2m, 2m) }\nroot { source: item }\n",
        BTreeMap::from([("flag".into(), Ty::Bool)]),
    );
    assert!(
        !diagnostics
            .iter()
            .any(|(_, severity)| *severity == Severity::Error)
    );
    assert!(!diagnostics.contains(&("bzi.constant_condition", Severity::Warning)));
}
