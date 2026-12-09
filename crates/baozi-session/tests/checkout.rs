use baozi_model::ModelBudget;
use baozi_model::recipe::text::{
    ParsedBziRecipe, TextParseBudget, format_recipe_bzi, parse_recipe_bzi,
};
use baozi_model::recipe::{ParamValue, TemplateBudget, UpAxis};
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
    assert!(built.build_key.is_none());
    assert!(built.data.get("spatial_summary").is_none());
    bytes
}

#[test]
fn bzi_checkout_round_trips_expanded_and_template_recipes_with_typed_overrides() {
    let session = Session::new(MemoryStore::new());
    let revision = commit(&session, TEMPLATE_EDIT);

    let expanded = checkout(&session, &revision, false);
    assert!(expanded.starts_with(b"bzi 1\noption up_axis = +Y\n"));
    let parsed = parse(&expanded, &revision);
    assert!(parsed.param_overrides.is_empty());

    let template = checkout(&session, &revision, true);
    let source = std::str::from_utf8(&template).unwrap();
    assert!(
        source.starts_with("bzi 1\noption up_axis = +Y\n"),
        "{source}"
    );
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
fn checkout_and_preview_keep_the_axis_of_a_legacy_bzi_template() {
    let session = Session::new(MemoryStore::new());
    let legacy = "\u{feff}bzi 1\r\nparam w: length = 2mm\r\nbody = box(w, 3mm, 4mm) # keep";
    let explicit = format!("{legacy}\r\noption up_axis = +Y\r\n");
    let mut revision = commit(
        &session,
        &json!({
            "tool": "edit", "request_id": "legacy-bzi", "expected_head": "force_latest",
            "ops": [{"op": "replace_recipe", "recipe": explicit}],
        })
        .to_string(),
    );
    revision.template_bzi_source = Some(legacy.into());
    let exported = revision
        .checkout_with_format(
            true,
            CheckoutRecipeFormat::Bzi,
            &ModelBudget::default(),
            usize::MAX,
        )
        .unwrap();
    assert_eq!(exported, explicit.as_bytes());
    assert_eq!(parse(&exported, &revision).recipe().up_axis, UpAxis::PosY);

    let parsed = revision
        .preview_bzi_expansion(
            &[("w".into(), ParamValue::Float(0.005))].into(),
            &SessionBudget::default(),
            &SessionControl::default(),
        )
        .unwrap();
    assert_eq!(parsed.recipe().up_axis, UpAxis::PosY);
    assert_eq!(
        parsed.resolved.resolved_params["w"],
        ParamValue::Float(0.005)
    );
}

#[test]
fn pivot_root_can_be_edited_and_checked_out_after_definition_rename() {
    let session = Session::new(MemoryStore::new());
    let source = r#"bzi 1
panel = box(20mm, 40mm, 60mm)
node {name: front_frame, translate: [0, 72mm, 148mm], rotate: [-15deg, 0, 0],
    children: [node {source: panel, name: face}]}
"#;
    let mut request = json!({"tool":"edit", "request_id":"install-pivot", "expected_head":"force_latest",
        "ops":[{"op":"replace_recipe", "recipe":source}]});
    let initial = commit(&session, &request.to_string());
    let template = checkout(&session, &initial, true);
    assert_eq!(parse(&template, &initial).recipe().roots[0].source, None);

    request["request_id"] = json!("update-pivot");
    request["ops"] = json!([
        {"op":"rename_def", "from":"panel", "to":"trim", "rewrite_refs":true},
        {"op":"upsert_root", "target":"append", "root":{"name":"new_frame"}},
        {"op":"upsert_root", "target":{"name":"new_frame"},
         "root":{"name":"new_frame", "transform":{"translate":[0,0.027,0]}}}
    ]);
    let edited = commit(&session, &request.to_string());
    let expanded = checkout(&session, &edited, false);
    let recipe = parse(&expanded, &edited);
    let roots = &recipe.recipe().roots;
    assert!(roots.iter().all(|root| root.source.is_none()));
    assert_eq!(roots[0].children[0].source.as_deref(), Some("trim"));
    assert_eq!(roots[1].transform.translate, [0.0, 0.027, 0.0]);

    request["request_id"] = json!("remove-referenced-trim");
    request["ops"] = json!([{"op":"remove_def", "name":"trim"}]);
    assert!(run(&session, request.clone()).rejected());

    request["request_id"] = json!("remove-pivot");
    request["ops"] = json!([
        {"op":"remove_root", "target":{"name":"front_frame"}},
        {"op":"remove_def", "name":"trim"}
    ]);
    let cleaned = commit(&session, &request.to_string());
    assert_eq!(
        parse(&checkout(&session, &cleaned, false), &cleaned)
            .recipe()
            .roots
            .len(),
        1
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
fn bzi_checkout_rejects_a_budget_shorter_than_the_header_before_decoding() {
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.max_artifact_bytes = 5;
        session_budget
    });
    let mut revision = commit(&session, TEMPLATE_EDIT);
    revision.recipe_canonical_json = "invalid JSON".into();
    revision.template_source_json = Some("invalid JSON".into());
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
fn bzi_checkout_prechecks_large_output_before_model_staging() {
    let session = Session::new(MemoryStore::new());
    let request = TEMPLATE_EDIT.replace(
        r#""schema_version":1,"#,
        &format!(r#""schema_version":1,"name":"{}","#, "part".repeat(2048)),
    );
    let revision = commit(&session, &request);
    let tight_memory = ModelBudget::default().with_max_memory_bytes(128);
    for template in [false, true] {
        let error = revision
            .checkout_with_format(template, CheckoutRecipeFormat::Bzi, &tight_memory, 32)
            .unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
        assert!(
            error
                .message
                .contains("formatted BZI bytes exceed limit 32")
        );
    }
}

#[test]
fn bzi_checkout_accepts_compact_output_from_padded_json() {
    let session = Session::new(MemoryStore::new());
    let request = TEMPLATE_EDIT.replace(
        r#""schema_version":1,"#,
        &format!(
            r#""schema_version":1,"name":"\u0062\u0061\u0067",{}"#,
            " ".repeat(2048),
        ),
    );
    let revision = commit(&session, &request);
    let text = checkout(&session, &revision, true);
    assert!(revision.template_source_json.as_ref().unwrap().len() > text.len());
    assert_eq!(
        parse(&text, &revision).recipe().name.as_deref(),
        Some("bag")
    );
    let format = |limit| {
        revision.checkout_with_format(
            true,
            CheckoutRecipeFormat::Bzi,
            &ModelBudget::default(),
            limit,
        )
    };
    assert_eq!(format(text.len()).unwrap(), text);
    let error = format(text.len() - 1).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(error.message.contains("formatted BZI bytes exceed limit"));
}

#[test]
fn bzi_checkout_enforces_default_readback_nodes_with_a_relaxed_session_budget() {
    let defaults = ModelBudget::default();
    let mut model = defaults.clone();
    model.max_nodes = defaults.max_nodes + 1;
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.model = model.clone();
        session_budget
    });
    let defs: serde_json::Map<_, _> = (0..model.max_nodes)
        .map(|index| (format!("part_{index}"), json!({"op":"box", "size":[1,1,1]})))
        .collect();
    let revision = commit(
        &session,
        &json!({
            "tool":"edit", "request_id":"relaxed", "expected_head":"force_latest",
            "ops":[{"op":"replace_recipe", "recipe":{
                "schema_version":1, "params":{}, "defs":defs,
            }}],
        })
        .to_string(),
    );
    let relaxed = format_recipe_bzi(
        &revision.recipe(&model).unwrap(),
        &model,
        &TextParseBudget::for_model(&model),
    )
    .unwrap();
    let error = parse_recipe_bzi(
        &relaxed,
        &defaults,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap_err();
    assert_eq!(
        error.into_model_error().kind,
        baozi_model::ModelErrorKind::BudgetExceeded
    );

    for template in [false, true] {
        let rejected = run(
            &session,
            json!({
                "tool":"build", "checkout_recipe":{"filename":"limited.bzi","format":"bzi","template":template},
            }),
        );
        assert!(rejected.artifacts.is_empty());
        assert_eq!(rejected.gate_failures[0].code, "budget_exceeded");
        assert!(rejected.gate_failures[0].message.contains("nodes"));
    }
}

#[test]
fn bzi_template_checkout_enforces_stricter_session_template_limits() {
    let store = MemoryStore::new();
    commit(&Session::new(store.clone()), TEMPLATE_EDIT);
    let session = Session::new(store).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.templates = TemplateBudget::default().with_max_params(1);
        session_budget
    });
    let rejected = run(
        &session,
        json!({
            "tool":"build", "checkout_recipe":{"filename":"limited.bzi","format":"bzi","template":true},
        }),
    );
    assert!(rejected.artifacts.is_empty());
    assert_eq!(rejected.gate_failures[0].code, "budget_exceeded");
    assert!(
        rejected.gate_failures[0]
            .message
            .contains("parameter declaration count")
    );
}

#[test]
fn cst_checkout_budgets_canonical_json() {
    let session = Session::new(MemoryStore::new());
    let revision = commit(
        &session,
        r#"{"tool":"edit","request_id":"empty-bzi","expected_head":"force_latest",
            "ops":[{"op":"replace_recipe","recipe":"bzi 1\n"}]}"#,
    );
    let model =
        ModelBudget::default().with_max_recipe_bytes(revision.recipe_canonical_json.len() - 1);
    let error = revision
        .checkout_with_format(true, CheckoutRecipeFormat::Bzi, &model, usize::MAX)
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(error.message.contains("canonical recipe"), "{error}");
    assert_eq!(checkout(&session, &revision, true), b"bzi 1\n");
}

#[test]
fn escaped_bzi_json_checkout_envelope_obeys_artifact_budget() {
    let source = format!("bzi 1\n{}", "# \"\\\n".repeat(512));
    let session = Session::new(MemoryStore::new());
    let revision = commit(
        &session,
        &json!({"tool":"edit","request_id":"escape-bzi","expected_head":"force_latest",
            "ops":[{"op":"replace_recipe","recipe":source}]})
        .to_string(),
    );
    let expected = revision.checkout(true).unwrap();
    assert!(expected.len() > source.len() * 3 / 2);
    let format = |limit| {
        revision.checkout_with_format(
            true,
            CheckoutRecipeFormat::Json,
            &ModelBudget::default(),
            limit,
        )
    };
    assert_eq!(format(expected.len()).unwrap(), expected);
    assert_eq!(
        format(expected.len() - 1).unwrap_err().kind,
        SessionErrorKind::BudgetExceeded
    );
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
