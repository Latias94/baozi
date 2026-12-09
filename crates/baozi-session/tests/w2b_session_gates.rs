#![forbid(unsafe_code)]

use baozi_model::ModelBudget;
use baozi_session::{
    ArtifactRole, MemoryStore, Session, SessionBudget, SessionControl, SessionReceipt,
};
use serde_json::{Value, json};

fn run(session: &Session, request: Value) -> SessionReceipt {
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

fn install(session: &Session) -> SessionReceipt {
    let receipt = run(
        session,
        json!({
            "tool":"edit", "request_id":"install", "expected_head":"force_latest",
            "verify":{"kinematic_sweep":{"exempt_direct_joint_neighbors":true}},
            "ops":[{"op":"replace_recipe", "recipe":{
                "schema_version":1,
                "defs":{"block":{"op":"box", "size":[1,1,1]}},
                "roots":[
                    {"source":"block", "name":"base", "rigid_body":{"kind":"static"},
                     "children":[{"source":"block", "name":"carriage",
                        "transform":{"translate":[0.75,0.1,0.15]},
                        "rigid_body":{"kind":"dynamic", "mass_kg":1},
                        "joint":{"kind":"prismatic", "name":"rail", "axis":[1,0,0],
                                 "limits":{"lower_m":0, "upper_m":0.1}}}]},
                    {"source":"block", "name":"obstacle", "transform":{"translate":[-1.2,0,0]}}
                ]
            }}]
        }),
    );
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    receipt
}

#[test]
fn incomplete_sweep_also_gates_a_confirmed_intersection() {
    let session = Session::new(MemoryStore::new());
    install(&session);
    let receipt = run(
        &session,
        json!({"tool":"query", "action":"lint", "verify":{
            "contact_config":{"near_gap_threshold_meters":0.5, "max_candidate_pairs":1}
        }}),
    );
    let report = &receipt.data["kinematic_sweep"];
    assert_eq!(report["passed"], false);
    assert_eq!(report["incomplete"], true);
    assert!(!receipt.finding_set_complete);
    assert_eq!(report["collisions"][0]["pose_label"], "rest");
    for code in ["kinematic_sweep.incomplete", "kinematic_sweep.intersecting"] {
        assert!(
            receipt
                .new_findings
                .iter()
                .any(|finding| finding.code == code)
        );
        assert!(receipt.gate_failures.iter().any(|gate| gate.code == code));
    }
    let intersection = receipt
        .gate_failures
        .iter()
        .find(|gate| gate.code == "kinematic_sweep.intersecting")
        .unwrap();
    for label in ["base", "carriage", "rest"] {
        assert!(intersection.message.contains(label), "{intersection:?}");
    }
}

#[test]
fn checkout_only_reads_the_revision_under_a_zero_geometry_budget() {
    let store = MemoryStore::new();
    let normal = Session::new(store.clone());
    let installed = install(&normal);
    let constrained = Session::new(store).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.model = ModelBudget::default().with_max_triangles(0);
        session_budget
    });
    let mut request = json!({"tool":"build", "checkout_recipe":{"filename":"model.json"}});
    let checkout = run(&constrained, request.clone());
    assert!(!checkout.rejected(), "{:?}", checkout.gate_failures);
    assert_eq!(checkout.head, installed.head);
    assert_eq!(checkout.artifacts.len(), 1);
    assert_eq!(checkout.artifacts[0].role, ArtifactRole::Recipe);
    assert!(checkout.build_key.is_none());
    assert!(checkout.audit_profile_key.is_none());
    assert!(checkout.data.get("kinematic_sweep").is_none());

    request["lint"] = json!({"kinematic_sweep":{}});
    let checked_build = run(&normal, request);
    assert!(checked_build.rejected());
    assert!(checked_build.artifacts.is_empty());
    assert_eq!(checked_build.data["kinematic_sweep"]["passed"], false);
}
