use baozi_core::CancellationToken;
use serde_json::{Value, json};

use super::super::check_recipe_graph;
use super::*;
use crate::budget::ModelBudget;

fn check(defs: Value, roots: Value) -> Result<(), ModelError> {
    let recipe =
        serde_json::from_value(json!({"schema_version": 1, "defs": defs, "roots": roots})).unwrap();
    check_recipe_graph(
        &recipe,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
    .map(|_| ())
}

fn unit_box() -> Value {
    json!({"op": "box", "size": [1, 1, 1]})
}

fn socket(name: &str) -> Value {
    json!({"name": name, "origin": [0, 0, 0], "up": [0, 1, 0], "forward": [0, 0, 1]})
}

fn attach(target: &str) -> Value {
    json!({"op": "attach_socket", "target": target, "target_socket": {"named": "pin"},
        "child": "base", "child_socket": {"anchor": "center"}})
}

#[test]
fn replacement_clears_previous_local_sockets_but_can_shadow_group_children() {
    let mut defs = json!({
        "base": unit_box(),
        "pinned": {"op": "define_sockets", "source": "base", "sockets": [socket("pin")]},
        "assembly": {"op": "group", "children": [{"source": "pinned"}, {"source": "pinned"}]},
        "overlay": {"op": "define_sockets", "source": "assembly", "sockets": [socket("pin")]},
        "replacement": {"op": "define_sockets", "source": "overlay", "sockets": [socket("other")]},
        "mounted": attach("overlay"),
    });
    check(defs.clone(), json!([])).unwrap();

    defs["mounted"]["target"] = json!("replacement");
    let ambiguous = check(defs.clone(), json!([])).unwrap_err();
    assert_eq!(ambiguous.kind, ModelErrorKind::DuplicateName);
    assert_eq!(ambiguous.node.as_deref(), Some("mounted"));

    defs["replacement"]["source"] = json!("pinned");
    let missing = check(defs, json!([])).unwrap_err();
    assert_eq!(missing.kind, ModelErrorKind::MissingSocket);
}

#[test]
fn boolean_clears_named_sockets_and_transform_preserves_them() {
    let mut defs = json!({
        "base": unit_box(),
        "pinned": {"op": "define_sockets", "source": "base", "sockets": [socket("pin")]},
        "shifted": {"op": "transform", "source": "pinned", "transform": {"translate": [1, 0, 0]}},
        "combined": {"op": "boolean", "operation": "union", "left": "pinned", "right": "shifted"},
        "mounted": attach("shifted"),
    });
    check(defs.clone(), json!([])).unwrap();
    defs["mounted"]["target"] = json!("combined");
    assert_eq!(
        check(defs, json!([])).unwrap_err().kind,
        ModelErrorKind::MissingSocket
    );
}

#[test]
fn explicit_group_children_participate_in_lookup_but_mounts_use_the_parent_source() {
    let mut defs = json!({
        "base": unit_box(),
        "pinned": {"op": "define_sockets", "source": "base", "sockets": [socket("pin")]},
        "assembly": {"op": "group", "children": [{"source": "base", "children": [{"source": "pinned"}]}]},
        "mounted": attach("assembly"),
    });
    check(defs.clone(), json!([])).unwrap();

    defs["assembly"]["children"][0]["source"] = json!("pinned");
    assert_eq!(
        check(defs.clone(), json!([])).unwrap_err().kind,
        ModelErrorKind::DuplicateName
    );
    defs["mounted"]["target"] = json!("pinned");
    let error = check(
        defs,
        json!([{"source": "base", "children": [
            {"source": "pinned"},
            {"source": "base", "attach": {"kind": "socket", "parent_socket": {"named": "pin"},
                "child_socket": {"anchor": "center"}}}
        ]}]),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::MissingSocket);
    assert_eq!(
        *error.subject.unwrap(),
        ModelErrorSubject::Placement {
            group: None,
            indices: vec![0, 1]
        }
    );
}

#[test]
fn missing_socket_lookup_memoizes_shared_subgraphs() {
    let mut defs = json!({"base": unit_box()});
    let mut child = "base".to_owned();
    for depth in 0..30 {
        let name = format!("branch_{depth}");
        defs[name.as_str()] =
            json!({"op": "group", "children": [{"source": &child}, {"source": &child}]});
        child = name;
    }
    defs["mounted"] = attach(&child);
    assert_eq!(
        check(defs, json!([])).unwrap_err().kind,
        ModelErrorKind::MissingSocket
    );
}

#[test]
fn external_anchors_are_deferred_but_structurally_empty_anchors_are_rejected() {
    let mut defs = json!({
        "base": unit_box(),
        "scan": {"op": "external_part", "logical_ref": "unavailable.glb"},
        "empty": {"op": "array_linear", "source": "base", "count": 0, "step": [1, 0, 0]},
        "stack": {"op": "place_on_top", "target": "scan", "child": "base"},
    });
    check(defs.clone(), json!([])).unwrap();
    defs["stack"]["target"] = json!("empty");
    assert_eq!(
        check(defs, json!([])).unwrap_err().kind,
        ModelErrorKind::MissingSocket
    );
}

#[test]
fn structural_references_cycles_and_shared_limits_are_checked() {
    let mut defs = json!({
        "source": {"op": "transform", "source": "missing", "transform": {}},
    });
    let error = check(defs.clone(), json!([])).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::UnknownReference);
    assert_eq!(error.node.as_deref(), Some("source"));
    defs["source"]["source"] = json!("source");
    assert_eq!(
        check(defs, json!([])).unwrap_err().kind,
        ModelErrorKind::CycleDetected
    );

    let recipe =
        serde_json::from_value(json!({"schema_version": 1, "defs": {"base": unit_box()}})).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    ledger.charge_work(ledger.max_work_steps()).unwrap();
    let error = check_recipe_graph(&recipe, &mut ledger, CsgControl::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);

    let token = CancellationToken::new();
    token.cancel();
    let control = CsgControl {
        cancel: Some(&token),
        ..CsgControl::default()
    };
    let error = check_recipe_graph(&recipe, &mut ledger, control).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
}
