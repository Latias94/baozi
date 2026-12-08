use super::*;
use crate::recipe::text::{NullResolver, modules::LegacyResolver, parser::parse_document};

#[test]
fn place_on_top_preserves_center_xy_in_lowered_json() {
    let source = r#"bzi 1
base = box(1m, 1m, 1m)
cap = box(10mm, 10mm, 10mm)
piped = base | place_on_top(cap, center_xy = false)
positional = place_on_top(base, cap, center_xy = true)
record = place_on_top { target: base, child: cap, center_xy: false }
legacy = base | place_on_top(cap, 1mm)
"#;
    let model = Default::default();
    let mut ledger = ModelLedger::new(&model);
    let limits = Default::default();
    let template = Default::default();
    let overrides = Default::default();
    let control = CsgControl::default();
    let options = Options::new(&limits, &template, control, Overrides::Typed(&overrides));
    let parsed = parse_document(source, &mut ledger, &limits, control, false).unwrap();
    let program = Program::link(
        source,
        parsed,
        None,
        &mut LegacyResolver(&NullResolver),
        &mut ledger,
        options,
    )
    .unwrap();
    let lowered = lower(&program, &mut ledger, options, None)
        .unwrap()
        .unwrap();
    let defs = &lowered.value["defs"];
    assert_eq!(defs["piped"]["center_xy"], false);
    assert_eq!(defs["positional"]["center_xy"], true);
    assert_eq!(defs["record"]["center_xy"], false);
    assert!(defs["legacy"].get("center_xy").is_none());

    let invalid = source.replace("center_xy = false", "center_xy = 1");
    let mut ledger = ModelLedger::new(&model);
    let parsed = parse_document(&invalid, &mut ledger, &limits, control, false).unwrap();
    let program = Program::link(
        &invalid,
        parsed,
        None,
        &mut LegacyResolver(&NullResolver),
        &mut ledger,
        options,
    )
    .unwrap();
    let error = lower(&program, &mut ledger, options, None).err().unwrap();
    assert_eq!(error.code(), Some("bzi.type_mismatch"));
    assert!(error.error.message.contains("expected bool"), "{error}");
}
