use baozi_model::recipe::TemplateBudget;

use super::*;

#[test]
fn signed_overrides_for_uint_survive_apply_checkout_and_reapply() {
    for (literal, value) in [("int(1)", 1), ("2", 2)] {
        let session = Session::new(MemoryStore::new());
        let source = format!("bzi 1\nparam n: uint = 0; override n = {literal}\n");
        commit(&session, edit("apply", vec![replace(&source, json!({}))]));
        let revision = inspect(&session);
        assert_eq!(revision.param_overrides["n"], ParamValue::Int(value));
        assert_eq!(
            revision.resolved_params["n"],
            ParamValue::Uint(value as u64)
        );
        let checked_out = checkout(&session, &revision, usize::MAX);
        assert_eq!(checked_out, source);

        let replay = Session::new(MemoryStore::new());
        commit(
            &replay,
            edit("reapply", vec![replace(&checked_out, json!({}))]),
        );
        assert_eq!(inspect(&replay), revision);
    }
}

fn assert_budget_rejected(session: &Session, request: Value, resource: &str) {
    let baseline = head(session);
    let failed = run(session, request);
    assert!(
        failed
            .gate_failures
            .iter()
            .any(|gate| { gate.code == "budget_exceeded" && gate.message.contains(resource) }),
        "{:?}",
        failed.gate_failures
    );
    assert!(!failed.committed && failed.artifacts.is_empty());
    assert_eq!(head(session), baseline);
}

#[test]
fn legacy_expression_steps_accumulate_across_edits_and_cst_checkout() {
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.templates = TemplateBudget::default().with_max_eval_steps(3);
        session_budget
    });
    let source = "bzi 1\nparam w: float = 1.0\nbody = box($(w + 2), 1, 1)";
    commit(&session, edit("initial", vec![replace(source, json!({}))]));
    checkout(&session, &inspect(&session), usize::MAX);

    let first = set("w", json!(2.0));
    let second = set("w", json!(3.0));
    assert_budget_rejected(
        &session,
        edit("batch", vec![first.clone(), second.clone()]),
        "steps",
    );
    let mut with_checkout = edit("checkout", vec![first.clone()]);
    with_checkout["outputs"] =
        json!({"checkout_recipe":{"filename":"template.bzi","format":"bzi","template":true}});
    assert_budget_rejected(&session, with_checkout, "steps");
    commit(&session, edit("first", vec![first]));
    commit(&session, edit("second", vec![second]));
}

#[test]
fn json_replacement_and_set_param_share_node_budget_with_bzi() {
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.model = {
            let mut budget = ModelBudget::default();
            budget.max_nodes = 1;
            budget
        };
        session_budget
    });
    let json_replace = json!({"op":"replace_recipe", "recipe":{
        "schema_version":1, "params":{"w":{"type":"float","default":1.0}},
        "defs":{"body":{"op":"box","size":[{"$param":"w"},1,1]}}
    }});
    let bzi_replace = replace("bzi 1\nother = box(1, 1, 1)", json!({}));
    assert_budget_rejected(
        &session,
        edit(
            "replace-both",
            vec![json_replace.clone(), bzi_replace.clone()],
        ),
        "nodes",
    );
    commit(&session, edit("install-json", vec![json_replace]));
    let change = set("w", json!(2.0));
    assert_budget_rejected(
        &session,
        edit(
            "set-then-replace",
            vec![change.clone(), bzi_replace.clone()],
        ),
        "nodes",
    );
    commit(&session, edit("set-only", vec![change]));
    commit(&session, edit("replace-bzi", vec![bzi_replace]));
}

#[test]
fn expanded_bzi_checkout_shares_the_edit_node_budget() {
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.model = {
            let mut budget = ModelBudget::default();
            budget.max_nodes = 1;
            budget
        };
        session_budget
    });
    let source = "bzi 1\nparam w: float = 1.0\nbody = box($w, 1, 1)";
    commit(&session, edit("initial", vec![replace(source, json!({}))]));
    let checkout = json!({"filename":"expanded.bzi","format":"bzi","template":false});
    let built = run(
        &session,
        json!({"tool":"build", "checkout_recipe":checkout}),
    );
    assert!(!built.rejected(), "{:?}", built.gate_failures);
    assert_eq!(built.artifacts.len(), 1);

    let change = set("w", json!(2.0));
    let mut request = edit("edit-with-output", vec![change.clone()]);
    request["outputs"] = json!({"checkout_recipe":checkout});
    assert_budget_rejected(&session, request, "nodes");
    commit(&session, edit("edit-only", vec![change]));
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn cancelled_asset_activation_allows_a_later_structural_ingest() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("source.mesh"), [1, 2, 3]).unwrap();
    let session = Session::new(MemoryStore::new()).with_host(InlineAsset);
    let source =
        "bzi 1\nparam active: bool = false\nif active { unused = external_part(\"source.mesh\") }";
    let request = edit(
        "toggle-then-upsert",
        vec![
            replace(source, json!({})),
            set("active", json!(true)),
            set("active", json!(false)),
            json!({"op":"upsert_def", "name":"added", "def":{
                "op":"external_part", "logical_ref":"source.mesh"
            }}),
        ],
    );
    let mut control = SessionControl::default();
    control.asset_root = Some(root.path().canonicalize().unwrap());
    let receipt = session
        .execute_json(&request.to_string(), &control)
        .unwrap();
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    let revision = inspect(&session);
    assert!(!revision.template_attached());
    assert!(revision.asset_lock.assets.contains_key("source.mesh"));
}

#[test]
fn bzi_work_budget_carries_across_ops_and_edit_checkout_readback() {
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.model = {
            let mut budget = ModelBudget::default();
            budget.max_nodes = 3;
            budget
        };
        session_budget
    });
    let source = "bzi 1\nparam x: bool = false\nbase = box(1,1,1)\nif x { extra = box(1,1,1) }";
    commit(&session, edit("initial", vec![replace(source, json!({}))]));
    let baseline = head(&session);
    let mut checkout = edit("checkout", vec![set("x", json!(true))]);
    checkout["outputs"] =
        json!({"checkout_recipe":{"filename":"template.bzi","template":true,"format":"bzi"}});
    let batch = edit("batch", vec![set("x", json!(true)); 3]);
    for request in [batch, checkout] {
        let failed = run(&session, request);
        assert!(
            failed
                .gate_failures
                .iter()
                .any(|gate| gate.code == "budget_exceeded"),
            "{:?}",
            failed.gate_failures
        );
        assert!(!failed.committed && failed.artifacts.is_empty());
        assert_eq!(head(&session), baseline);
    }
    commit(&session, edit("single", vec![set("x", json!(true))]));
}
