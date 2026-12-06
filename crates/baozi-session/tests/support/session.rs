use baozi_session::{
    EditOp, EditRequest, ExpectedHead, Session, SessionControl, SessionReceipt, SessionRequest,
};
use serde_json::{Value, json, value::RawValue};

pub fn raw(recipe: &str) -> Box<RawValue> {
    RawValue::from_string(recipe.to_owned()).unwrap()
}

pub fn run(session: &Session, request: Value) -> SessionReceipt {
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

pub fn apply(session: &Session, id: &str, name: &str) -> SessionReceipt {
    let receipt = session
        .execute(
            edit(id, ExpectedHead::ForceLatest, name),
            &SessionControl::default(),
        )
        .unwrap();
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    receipt
}

pub fn edit(id: &str, expected_head: ExpectedHead, name: &str) -> SessionRequest {
    let recipe = serde_json::value::to_raw_value(&json!({
        "schema_version": 1, "name": name,
        "defs": { "block": {"op": "box", "size": [1.0, 1.0, 1.0]} },
        "roots": [{"source": "block"}],
    }))
    .unwrap();
    SessionRequest::Edit(EditRequest::new(
        id,
        expected_head,
        vec![EditOp::ReplaceRecipe {
            recipe,
            params: Default::default(),
            refresh_assets: false,
        }],
    ))
}

pub fn history(session: &Session, mut args: Value) -> SessionReceipt {
    args["tool"] = json!("history");
    args["expected_head"] = json!("force_latest");
    let receipt = run(session, args);
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    receipt
}
