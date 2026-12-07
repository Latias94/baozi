use std::collections::BTreeMap;

use baozi_core::CancellationToken;
use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::{
    NullResolver, TextParseBudget, check_recipe_bzi, format_source_bzi,
    format_source_bzi_with_control, parse_recipe_bzi, parse_recipe_bzi_with_params,
};
use baozi_model::recipe::{NodeDef, ParamValue, TemplateBudget};
use baozi_model::selector::{AdjacentFaceMatch, EdgeSelector};
use baozi_model::{ModelBudget, ModelErrorKind};

fn formatted(source: &str) -> String {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let output = format_source_bzi(source, &budget, &limits).unwrap();
    assert_eq!(
        format_source_bzi(&output, &budget, &limits).unwrap(),
        output
    );
    output
}

#[test]
fn layouts_wrap_breakable_groups_to_one_hundred_columns() {
    let source = "bzi 1\npart prism(first_dimension:length,second_dimension:length,third_dimension:length,another_dimension:length,extra_dimension:length)->shape{box(first_dimension,second_dimension,third_dimension)}";
    let output = formatted(source);
    assert!(
        output.contains("part prism(\n    first_dimension: length,\n"),
        "{output}"
    );
    assert!(
        output.lines().all(|line| line.chars().count() <= 100),
        "{output}"
    );
    let trailing = "bzi 1\np=box(first_dimension,second_dimension,third_dimension) # this long trailing comment is anchored after the closing parenthesis";
    let output = formatted(trailing);
    assert!(output.contains("p = box(\n    first_dimension,\n"));
    assert!(output.contains(") # this long trailing comment"));
    assert!(output.lines().all(|line| line.chars().count() <= 100));
}

#[test]
fn anchors_stay_between_the_same_tokens_including_at_eof() {
    let source = "\u{feff}# lead\nbzi 1\n\n\np=box(1 # before\n,2,3) # trailing\n\
                  | // pipe argument\ntranslate(1,2,3)\n\
                  if true {# empty\n} // alternate\nelse # branch\n{ }\n// eof";
    let output = formatted(source);
    // The leading pipe is indented and both comments stay in their original token gaps.
    assert_eq!(
        output,
        "\u{feff}# lead\nbzi 1\n\np = box(\n    1 # before\n    ,\n    2,\n    3\n) # trailing\n\
         \x20\x20| // pipe argument\n    translate(1, 2, 3)\n\
         if true { # empty\n} // alternate\nelse # branch\n{}\n// eof\n"
    );
}

#[test]
fn frozen_bytes_do_not_inherit_document_eol() {
    let source = "bzi 1\r\np=box($(1+\n2),2,3)\r\nroot{source:p}";
    let output = formatted(source);
    assert!(output.contains("box(\r\n    $(1+\n2),\r\n"), "{output:?}");
    let limits = TemplateBudget::default().with_max_expr_bytes(4);
    for input in [source, &output] {
        parse_recipe_bzi(
            input,
            &ModelBudget::default(),
            &TextParseBudget::default(),
            &limits,
        )
        .unwrap();
    }
    let marked = "bzi 1\r\np = box($ # before (\r\n(1 + # ) not the close\n2), 2, 3)\r\n";
    let output = formatted(marked);
    assert!(output.contains("$ # before (\r\n(1 + # ) not the close\n2)"));
}

#[test]
fn formatting_does_not_run_asserts_but_rejects_syntax_errors() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let source = "bzi 1\nparam enabled:bool=false\nassert enabled,\"requires enabled\"";
    assert!(parse_recipe_bzi(source, &budget, &limits, &TemplateBudget::default()).is_err());
    assert!(formatted(source).contains("assert enabled, \"requires enabled\""));
    assert_eq!(formatted("bzi 1"), "bzi 1\n");
    assert_eq!(formatted("\u{feff}bzi 1\r\n"), "\u{feff}bzi 1\r\n");
    assert!(format_source_bzi("bzi 1\nx=box(", &budget, &limits).is_err());
}

#[test]
fn model_and_text_limits_and_cancellation_are_enforced() {
    let source = "bzi 1\np=box(1,2,3)";
    let budget = ModelBudget::default();
    let limits = TextParseBudget {
        max_formatted_bytes: source.len(),
        ..TextParseBudget::default()
    };
    assert_eq!(
        format_source_bzi(source, &budget, &limits)
            .unwrap_err()
            .error
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    let cancel = CancellationToken::default();
    cancel.cancel();
    assert_eq!(
        format_source_bzi_with_control(
            source,
            &budget,
            &TextParseBudget::default(),
            CsgControl {
                cancel: Some(&cancel),
                ..CsgControl::default()
            },
        )
        .unwrap_err()
        .error
        .kind,
        ModelErrorKind::Cancelled
    );
}

#[test]
fn bevel_edges_check_and_format_preserve_typed_calls() {
    let source = r#"bzi 1
param r:length=2mm
param segs:uint=4
body=box(40mm,20mm,40mm)
flat=bevel_edges(body,convex,r)
chamfered=body|bevel_edges(convex,r)
rounded=bevel_edges(body,convex,r,segs)
rim=body|bevel_edges({and:[{face_tag:{tag:"cap_top",match_mode:any}},{dihedral_angle_gt:1deg}]},r/2,segs+1)
roots[{source:flat},{source:chamfered},{source:rounded},{source:rim}]
"#;
    let output = formatted(source);
    let overrides = BTreeMap::from([
        ("r".into(), ParamValue::Float(0.004)),
        ("segs".into(), ParamValue::Uint(5)),
    ]);
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let templates = TemplateBudget::default();
    let parse = |input| {
        parse_recipe_bzi_with_params(input, &overrides, &budget, &limits, &templates).unwrap()
    };
    let before = parse(source);
    let after = parse(&output);
    assert_eq!(
        before.recipe().to_canonical_json().unwrap(),
        after.recipe().to_canonical_json().unwrap()
    );
    let digest = before.recipe().digest().unwrap();
    assert_eq!(after.recipe().digest().unwrap(), digest);
    let NodeDef::BevelEdges {
        selector,
        width,
        segments,
        ..
    } = &after.recipe().defs["rim"]
    else {
        panic!("expected a bevel on the top rim");
    };
    assert_eq!((*width, *segments), (0.002, 6));
    assert_eq!(
        *selector,
        EdgeSelector::And(vec![
            EdgeSelector::FaceTag {
                tag: "cap_top".into(),
                match_mode: AdjacentFaceMatch::Any
            },
            EdgeSelector::DihedralAngleGt(1.0),
        ])
    );
    for input in [source, &output] {
        let report = check_recipe_bzi(
            input,
            &overrides,
            &budget,
            &limits,
            &templates,
            CsgControl::default(),
            &NullResolver,
        );
        assert_eq!(
            report.lowered_digest.as_deref(),
            Some(digest.as_str()),
            "{:#?}",
            report.diagnostics
        );
    }
}

#[test]
fn equivalent_for_multiple_explicit_override_maps() {
    let source = r#"bzi 1
param bolt_count:uint=5 [4..12]
param with_boss:bool=true
param exact:float=0.0
override exact=float(-0.0)
override bolt_count=uint(6)
fn bolt_angle(index:uint,count:uint)->angle {360deg*index/count}
part bolt(index:uint,count:uint)->shape {
let polar=bolt_angle(index,count)
cylinder(3mm,30mm,24)|translate(31mm*cos(polar),0,31mm*sin(polar))
}
assert bolt_count>=4
plate=cylinder(45mm,10mm,64)
stock=union(plate,if with_boss{cylinder(14mm,12mm,32)|translate(0,9mm,0)})
flange=stock|difference(for index in 0..bolt_count {bolt(index,bolt_count)})
root{source:flange}
fn section(hollow:bool)->profile {
let rim=[[-8mm,-8mm],[8mm,-8mm],[8mm,8mm],[-8mm,8mm]]
let bore=[[-4mm,-4mm],[-4mm,4mm],[4mm,4mm],[4mm,-4mm]]
profile{outer:rim,holes:if hollow{[bore]}else{[]}}
}
fn straight()->path {path{points:[[0,0,0],[100mm,0,0]],closed:false,up_hint:[0,1,0],twist_deg:1rad}}
tube=sweep{profile:section(with_boss),path:straight()}
root{source:tube}
"#;
    let output = formatted(source);
    for overrides in [
        BTreeMap::new(),
        BTreeMap::from([
            ("bolt_count".into(), ParamValue::Uint(8)),
            ("with_boss".into(), ParamValue::Bool(false)),
            ("exact".into(), ParamValue::Float(5e-324)),
        ]),
        BTreeMap::from([("bolt_count".into(), ParamValue::Uint(5))]),
    ] {
        let parse = |input| {
            parse_recipe_bzi_with_params(
                input,
                &overrides,
                &ModelBudget::default(),
                &TextParseBudget::default(),
                &TemplateBudget::default(),
            )
            .unwrap()
        };
        let before = parse(source);
        let after = parse(&output);
        assert_eq!(before.template_json, after.template_json);
        assert_eq!(
            before.recipe().to_canonical_json().unwrap(),
            after.recipe().to_canonical_json().unwrap()
        );
        assert_eq!(
            before.recipe().digest().unwrap(),
            after.recipe().digest().unwrap()
        );
        assert_eq!(before.param_overrides, after.param_overrides);
        assert_eq!(
            before.resolved.resolved_params,
            after.resolved.resolved_params
        );
        for (name, value) in &before.param_overrides {
            if let ParamValue::Float(value) = value {
                let ParamValue::Float(other) = after.param_overrides[name] else {
                    panic!("lost float variant");
                };
                assert_eq!(value.to_bits(), other.to_bits());
            }
        }
    }
}
