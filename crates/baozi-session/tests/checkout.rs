use baozi_model::ModelBudget;
use baozi_model::recipe::text::{ParsedBziRecipe, TextParseBudget, parse_recipe_bzi};
use baozi_model::recipe::{ParamValue, TemplateBudget};
use baozi_session::{
    ArtifactRole, CheckoutRecipeFormat, CheckoutRecipeSpec, ExportSpec, MemoryStore, ObjectKind,
    RecipeRevision, Session, SessionBudget, SessionControl, SessionErrorKind, object_id,
};
use serde_json::json;

fn run(session: &Session, request: serde_json::Value) -> baozi_session::SessionReceipt {
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

const TEMPLATE_EDIT: &str = r#"{
    "tool":"edit", "request_id":"attach", "expected_head":"force_latest",
    "ops":[{"op":"replace_recipe", "recipe":{
        "schema_version":1,
        "params":{
            "width":{"type":"uint","default":2},
            "offset":{"type":"float","default":0.25}
        },
        "defs":{"body":{"op":"box","size":[{"$param":"width"},1,1]}},
        "roots":[{"source":"body","transform":{"translate":[{"$param":"offset"},0,0]}}]
    },"params":{"width":{"kind":"uint","value":1},"offset":-0.0}}]
}"#;

fn commit(session: &Session, request: &str) -> RecipeRevision {
    let receipt = session
        .execute_json(request, &SessionControl::default())
        .unwrap();
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    let inspect = run(session, json!({"tool":"query", "action":"inspect"}));
    serde_json::from_str(&inspect.data["revision"].to_string()).unwrap()
}

fn parse(bytes: &[u8], revision: &RecipeRevision) -> ParsedBziRecipe {
    let parsed = parse_recipe_bzi(
        std::str::from_utf8(bytes).unwrap(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap();
    assert_eq!(
        parsed.recipe().to_canonical_json().unwrap(),
        revision.recipe_canonical_json
    );
    assert_eq!(parsed.recipe().digest().unwrap(), revision.recipe_digest);
    parsed
}

fn checkout(session: &Session, revision: &RecipeRevision, template: bool) -> Vec<u8> {
    let bytes = revision
        .checkout_with_format(
            template,
            CheckoutRecipeFormat::Bzi,
            &ModelBudget::default(),
            usize::MAX,
        )
        .unwrap();
    let built = run(
        session,
        json!({
            "tool": "build", "checkout_recipe": {"filename": "checkout.bzi", "template": template, "format": "bzi"},
        }),
    );
    assert!(!built.rejected(), "{:?}", built.gate_failures);
    assert_eq!(built.artifacts.len(), 1);
    assert_eq!(built.artifacts[0].role, ArtifactRole::Recipe);
    assert_eq!(
        built.artifacts[0].object_id,
        object_id(ObjectKind::Artifact, &bytes)
    );
    assert_eq!(built.data, json!({}));
    bytes
}

#[test]
fn bzi_checkout_round_trips_expanded_and_template_recipes_with_typed_overrides() {
    let session = Session::new(MemoryStore::new());
    let revision = commit(&session, TEMPLATE_EDIT);

    let expanded = checkout(&session, &revision, false);
    assert!(expanded.starts_with(b"bzi 1\n"));
    let parsed = parse(&expanded, &revision);
    assert!(parsed.param_overrides.is_empty());

    let template = checkout(&session, &revision, true);
    let source = std::str::from_utf8(&template).unwrap();
    assert!(source.contains("override width = uint(1)"), "{source}");
    assert!(source.contains("override offset = float(-0.0)"), "{source}");
    let parsed = parse(&template, &revision);
    assert_eq!(parsed.param_overrides["width"], ParamValue::Uint(1));
    let ParamValue::Float(offset) = parsed.param_overrides["offset"] else {
        panic!("expected a float override");
    };
    assert_eq!(offset.to_bits(), (-0.0_f64).to_bits());

    let json = revision.checkout(true).unwrap();
    assert_eq!(
        revision
            .checkout_with_format(
                true,
                CheckoutRecipeFormat::Json,
                &ModelBudget::default(),
                json.len()
            )
            .unwrap(),
        json
    );
    let legacy = run(
        &session,
        json!({"tool":"build", "checkout_recipe":{"filename":"legacy.bzi","template":true}}),
    );
    assert_eq!(
        legacy.artifacts[0].object_id,
        object_id(ObjectKind::Artifact, &json)
    );
}

#[test]
fn bzi_checkout_accepts_the_m5_252_level_selector() {
    let session = Session::new(MemoryStore::new());
    let selector = format!(r#"{}"all"{}"#, r#"{"not":"#.repeat(252), "}".repeat(252));
    let request = format!(
        r#"{{
        "tool":"edit", "request_id":"deep", "expected_head":"force_latest",
        "ops":[{{"op":"replace_recipe", "recipe":{{"schema_version":1,"defs":{{
            "body":{{"op":"box","size":[1,1,1]}},
            "tagged":{{"op":"tag_faces","source":"body","selector":{selector},"tag":"part"}}
        }}}}}}]
    }}"#
    );
    let revision = commit(&session, &request);
    let text = checkout(&session, &revision, false);
    parse(&text, &revision);
}

#[test]
fn bzi_checkout_rejects_the_artifact_budget_in_the_formatter() {
    let session = Session::new(MemoryStore::new()).with_budget(SessionBudget {
        max_artifact_bytes: 5,
        ..SessionBudget::default()
    });
    let revision = commit(&session, TEMPLATE_EDIT);
    for template in [false, true] {
        let error = revision
            .checkout_with_format(
                template,
                CheckoutRecipeFormat::Bzi,
                &ModelBudget::default(),
                5,
            )
            .unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
        assert!(error.message.contains("formatted BZI bytes exceed limit 5"));
        let rejected = run(
            &session,
            json!({
                "tool":"build", "checkout_recipe":{"filename":"limited.bzi","format":"bzi","template":template},
            }),
        );
        assert!(rejected.artifacts.is_empty());
        assert_eq!(rejected.gate_failures[0].code, "budget_exceeded");
        assert!(
            rejected.gate_failures[0]
                .message
                .contains("formatted BZI bytes exceed limit 5")
        );
    }
}

#[test]
fn default_output_options_preserve_m5_wire_bytes() {
    let legacy_export = r#"{"filename":"model.glb","format":null,"bake_at":null}"#;
    let export: ExportSpec = serde_json::from_str(legacy_export).unwrap();
    assert_eq!(export.compress, None);
    assert_eq!(serde_json::to_string(&export).unwrap(), legacy_export);

    let legacy_checkout = r#"{"filename":"model.bzi","template":false,"asset_lock_filename":null}"#;
    let checkout: CheckoutRecipeSpec = serde_json::from_str(legacy_checkout).unwrap();
    assert_eq!(checkout.format, CheckoutRecipeFormat::Json);
    assert_eq!(serde_json::to_string(&checkout).unwrap(), legacy_checkout);
}
