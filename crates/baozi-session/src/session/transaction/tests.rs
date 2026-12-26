use super::*;
use crate::{EditOp, ExpectedHead, MemoryStore, SessionBudget, SessionErrorKind};

// Bytes and digest captured from M5, including a Strict policy and a default JSON checkout.
const M5_REQUEST: &str = concat!(
    r#"{"tool":"edit","request_id":"m5-strict","expected_head":"force_latest","ops":[{"op":"replace_recipe","recipe":{"schema_version":1,"params":{"width":{"type":"float","default":1.25}},"defs":{"block":{"op":"box","size":[{"$param":"width"},1,1]}},"roots":[{"source":"block"}]},"params":{"width":1.25},"refresh_assets":false}],"#,
    r#""asset_ingest":null,"import_policy":{"strict":true,"image_load_policy":"load","required_formats":[]},"#,
    r#""verify":{"fail_on":"error","strict":true,"max_texture_size":null,"for_export":null,"contact_config":{"enabled":false,"contact_tolerance_meters":0.0001,"near_gap_threshold_meters":0.005,"warn_on_near_gap":false,"fail_on_unknown":true,"max_bodies":4096,"max_candidate_pairs":65536,"max_triangle_checks":5000000,"max_reported_pairs":256,"max_memory_bytes":67108864},"pose":{"kind":"rest"}},"#,
    r#""outputs":{"delivery":{"target":"none","output_format":null,"optimize":null,"pack_uvs":false,"uv_padding":null,"uv_resolution":null,"uv_scope":null,"uv_destination":null,"normal_handedness":"auto","compress":null,"max_texture_size":null,"embed_mating_metadata":false},"renders":[],"exports":[],"visual_diff":null,"checkout_recipe":{"filename":"model.bzi","template":false,"asset_lock_filename":null}},"materialize":null}"#,
);
const M5_DIGEST: &str = "a1301b6b465a2b3b10df4045188ba5eee399e1b25d1878f5ea57d49010a76b54";

#[test]
fn role_filter_aliases_preserve_the_legacy_edit_intent_digest() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let request = |role: &str| {
        M5_REQUEST.replace(
            r#""max_memory_bytes":67108864}"#,
            &format!(r#""max_memory_bytes":67108864,"role_filter":"{role}"}}"#),
        )
    };
    let legacy_digest = "fda8d181371dc3375cc67ba2f28c9a5e96aaa06579a3286f6c040e2c1cef15e8";
    for role in ["CollisionOnly", "collision_only", "collider"] {
        let parsed: SessionRequest = serde_json::from_str(&request(role)).unwrap();
        assert_eq!(session.intent_digest(&parsed).unwrap(), legacy_digest);
        let receipt = session.execute(parsed, &control).unwrap();
        assert!(receipt.committed);
        assert_eq!(receipt.replayed, role != "CollisionOnly");
    }
}

#[test]
fn legacy_render_keeps_its_intent_bytes() {
    let legacy = M5_REQUEST.replace(
        r#""renders":[]"#,
        r#""renders":[{"filename":"clay.png","mode":"clay","view":"iso","size":256}]"#,
    );
    let request: SessionRequest = serde_json::from_str(&legacy).unwrap();
    let session = Session::new(MemoryStore::new());
    assert_eq!(serde_json::to_string(&request).unwrap(), legacy);
    assert_eq!(
        session.intent_digest(&request).unwrap(),
        "a7c783676efd148c47c8da43995eb6bf29ef608806fde3b01d9eec5f5370730b",
    );
    let explicit_nulls = legacy.replace(
        r#""size":256}"#,
        r#""size":256,"studio_ibl":null,"ghost_alpha":null,"focus_part":null,"clip_plane":null}"#,
    );
    let with_nulls = serde_json::from_str(&explicit_nulls).unwrap();
    assert_eq!(serde_json::to_string(&with_nulls).unwrap(), legacy);
    assert_eq!(
        session.intent_digest(&with_nulls).unwrap(),
        session.intent_digest(&request).unwrap(),
    );
}

#[test]
fn legacy_compile_profile_replays_and_weighting_changes_revision_identity() {
    const PROFILE: &str = concat!(
        r#"{"default_engine":"auto","validate_f32_export_precision":false,"smooth_angle_deg":30.0,"#,
        r#""check_coarse_overlap":false,"embed_mating_metadata":false}"#,
    );
    let legacy = M5_REQUEST.replace("m5-strict", "legacy-profile").replace(
        r#""refresh_assets":false}]"#,
        &format!(r#""refresh_assets":false}},{{"op":"set_compile_profile","profile":{PROFILE}}}]"#),
    );
    let control = SessionControl::default();
    let session = Session::new(MemoryStore::new());
    let request: SessionRequest = serde_json::from_str(&legacy).unwrap();
    assert_eq!(serde_json::to_string(&request).unwrap(), legacy);
    assert_eq!(
        session.intent_digest(&request).unwrap(),
        "8eca4ce6d208721792dc940e2dfcb5fdf5bd934a968d1baa016d91a4372cfcef"
    );
    let first = session.execute(request, &control).unwrap();
    assert!(first.committed);

    let revision_id = first.head.recipe_rev.as_deref().unwrap();
    let store = session.store.maint(false, &control).unwrap();
    let bytes = store
        .get_object(ObjectKind::RecipeRev, revision_id)
        .unwrap();
    assert!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .contains(&format!(r#""compile_profile":{PROFILE}"#))
    );
    let stored = read_revision(&store, Some(revision_id)).unwrap().unwrap();
    assert_eq!(
        stored.compile_profile.normal_weighting,
        baozi_model::NormalWeighting::TriangleArea
    );
    assert_eq!(
        object_id(ObjectKind::RecipeRev, &encode_revision(&stored).unwrap()),
        revision_id
    );
    drop(store);

    let with_weighting = |weighting| {
        legacy.replace(
            PROFILE,
            &format!(
                r#"{},"normal_weighting":"{weighting}"}}"#,
                &PROFILE[..PROFILE.len() - 1]
            ),
        )
    };
    let replay = session
        .execute_json(&with_weighting("triangle_area"), &control)
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.head.recipe_rev, first.head.recipe_rev);
    assert_eq!(replay.build_key, first.build_key);

    let weighted = with_weighting("face_weighted");
    assert_eq!(
        session.execute_json(&weighted, &control).unwrap_err().kind,
        SessionErrorKind::IdempotencyConflict
    );
    let second = session
        .execute_json(
            &weighted.replace("legacy-profile", "weighted-profile"),
            &control,
        )
        .unwrap();
    assert!(second.committed, "{:?}", second.gate_failures);
    assert!(second.changed_parts.unwrap().profile_changed);
    assert_ne!(second.head.recipe_rev, first.head.recipe_rev);
    assert_ne!(second.build_key, first.build_key);

    let restored = session
        .execute_json(
            &with_weighting("triangle_area").replace("legacy-profile", "restored-profile"),
            &control,
        )
        .unwrap();
    assert!(restored.committed);
    assert!(restored.changed_parts.unwrap().profile_changed);
    assert_eq!(restored.head.recipe_rev, first.head.recipe_rev);
    assert_eq!(restored.build_key, first.build_key);
}

#[test]
fn m5_request_with_an_export_and_checkout_keeps_its_intent_digest() {
    let legacy = M5_REQUEST.replace(
        r#""exports":[]"#,
        r#""exports":[{"filename":"model.glb","format":null,"bake_at":null}]"#,
    );
    let request: SessionRequest = serde_json::from_str(&legacy).unwrap();
    let session = Session::new(MemoryStore::new());
    assert_eq!(serde_json::to_string(&request).unwrap(), legacy);
    assert_eq!(
        session.intent_digest(&request).unwrap(),
        "818ed3ac97323e33a452350119ead73d2e0d1123735c43748e04de2bdfd0498c",
    );
}

#[test]
fn m5_strict_request_retains_intent_bytes_replay_and_expiration() {
    let session = Session::new(MemoryStore::new()).with_budget(SessionBudget {
        max_retained_receipts: 2,
        ..SessionBudget::default()
    });
    let control = SessionControl::default();
    let request: SessionRequest = serde_json::from_str(M5_REQUEST).unwrap();
    assert_eq!(serde_json::to_string(&request).unwrap(), M5_REQUEST);
    assert_eq!(session.intent_digest(&request).unwrap(), M5_DIGEST);

    let first = session.execute(request.clone(), &control).unwrap();
    assert!(first.committed, "{:?}", first.gate_failures);
    {
        let store = session.store.maint(false, &control).unwrap();
        let head = store.commit(false, &control).unwrap().read_head().unwrap();
        let index = ReceiptIndex::load(&store, &head).unwrap();
        assert_eq!(index.entries["m5-strict"].request_digest, M5_DIGEST);
    }
    let advance = |id: &str| {
        let receipt = session
            .execute(
                SessionRequest::Edit(EditRequest::new(
                    id,
                    ExpectedHead::ForceLatest,
                    vec![EditOp::SetName {
                        name: Some(id.into()),
                    }],
                )),
                &control,
            )
            .unwrap();
        assert!(receipt.committed, "{:?}", receipt.gate_failures);
        receipt.head
    };
    let SessionRequest::Edit(edit) = &request else {
        unreachable!("the M5 fixture is an edit");
    };
    let replay_resolved = |mut request: EditRequest| {
        let ops = std::mem::take(&mut request.ops);
        session.execute_edit_with_baseline(request, &control, false, |revision| {
            assert!(
                revision.is_none(),
                "resolve against the original genesis state"
            );
            Ok(ops.clone())
        })
    };
    let replay_legacy = || {
        session.execute_edit_with_baseline_plan(edit.clone(), &control, false, |_| {
            let legacy = edit.import_policy.clone().unwrap();
            let mut primary = legacy.clone();
            primary.gltf_strict_preset = Some(GltfStrictPresetRecord::KhronosValidator);
            Ok(BaselineEditPlan::new(edit.ops.clone(), Some(primary))
                .with_legacy_replay_policy(legacy))
        })
    };

    let newer = advance("second");
    for replay in [
        session.execute(request.clone(), &control),
        replay_resolved(edit.clone()),
        replay_legacy(),
    ] {
        let replay = replay.unwrap();
        assert!(replay.committed && replay.replayed);
        assert_eq!(replay.head, first.head);
        assert_eq!(replay.current_head.as_ref(), Some(&newer));
        assert_eq!(replay.artifacts, first.artifacts);
    }

    advance("third");
    for replay in [
        session.execute(request.clone(), &control),
        replay_resolved(edit.clone()),
        replay_legacy(),
    ] {
        let error = replay.unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::IdempotencyExpired);
        assert_eq!(error.original_commit_seq, Some(first.head.commit_seq));
        assert_eq!(error.original_commit_id, first.head.head_commit);
    }
    let mut explicit = edit.clone();
    explicit.import_policy.as_mut().unwrap().gltf_strict_preset =
        Some(GltfStrictPresetRecord::KhronosValidator);
    for replay in [
        session.execute(SessionRequest::Edit(explicit.clone()), &control),
        replay_resolved(explicit),
    ] {
        assert_eq!(
            replay.unwrap_err().kind,
            SessionErrorKind::IdempotencyConflict
        );
    }
}

#[test]
fn receipt_index_entries_keep_the_legacy_wire_schema() {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyEntry {
        request_digest: String,
        commit_seq: u64,
        commit_id: String,
        receipt_object: Option<String>,
    }

    let store = MemoryStore::new();
    let session = Session::new(store);
    let control = SessionControl::default();
    let authored = session.execute_json(M5_REQUEST, &control).unwrap();
    let checkpoint = session.execute_json(
        r#"{"tool":"history","action":"checkpoint_create","request_id":"checkpoint","expected_head":"force_latest","name":"fixture"}"#,
        &control,
    ).unwrap();
    let maint = session.store.maint(false, &control).unwrap();
    let head = maint.commit(false, &control).unwrap().read_head().unwrap();
    let index: serde_json::Value = maint
        .read_json(
            ObjectKind::ReceiptIndex,
            &head.receipt_index_object.unwrap(),
        )
        .unwrap();
    for (id, receipt) in [("m5-strict", authored), ("checkpoint", checkpoint)] {
        let entry: LegacyEntry = serde_json::from_value(index["entries"][id].clone()).unwrap();
        assert_eq!(entry.request_digest.len(), 64);
        assert_eq!(entry.commit_seq, receipt.head.commit_seq);
        assert_eq!(Some(entry.commit_id), receipt.head.head_commit);
        assert!(entry.receipt_object.is_some());
    }
    assert_eq!(index["entries"]["m5-strict"]["request_digest"], M5_DIGEST);
}

#[test]
fn dual_template_revisions_fail_serialization_and_cas_readback() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let receipt = session.execute_json(M5_REQUEST, &control).unwrap();
    let maint = session.store.maint(false, &control).unwrap();
    let mut revision = read_revision(&maint, receipt.head.recipe_rev.as_deref())
        .unwrap()
        .unwrap();
    let mut bytes = serde_json::to_value(&revision).unwrap();
    bytes["template_bzi_source"] = serde_json::json!("bzi 1");
    revision.template_bzi_source = Some("bzi 1".into());
    use serde::{Deserialize as _, Serialize as _};
    let direct_write =
        RecipeRevision::serialize(&revision, &mut serde_json::Serializer::new(Vec::new()));
    let encoded = bytes.to_string();
    let direct_read =
        RecipeRevision::deserialize(&mut serde_json::Deserializer::from_str(&encoded));
    for error in [direct_write.unwrap_err(), direct_read.unwrap_err()] {
        assert!(error.to_string().contains("both JSON and BZI templates"));
    }
    assert!(serde_json::to_vec(&revision).is_err());
    assert!(encode_revision(&revision).is_err());
    for value in [
        bytes.clone(),
        serde_json::json!({"revision": bytes, "input_protection": InputProtection::default()}),
    ] {
        let id = maint.put_json(ObjectKind::RecipeRev, &value).unwrap();
        let error = read_revision(&maint, Some(&id)).unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::StoreCorrupted);
        assert!(
            error.message.contains("both JSON and BZI templates"),
            "{error}"
        );
    }
}

#[test]
fn bzi_source_budget_counts_decoded_utf8_before_digest_or_edit_decoding() {
    // The raw token is wider than the limit, but decodes to exactly 256 bytes.
    let escaped = "a".repeat(256 - "bzi 1\n# é€😀\t\\\"".len());
    let raw = format!(r#""bzi 1\n# \u00e9\u20ac\ud83d\ude00\t\\\"{escaped}""#);
    let request = |recipe| {
        let frame = format!(
            r#"{{"tool":"edit","request_id":"source-size","expected_head":"force_latest","ops":[{{"op":"replace_recipe","recipe":{recipe}}}]}}"#
        );
        serde_json::from_str::<SessionRequest>(&frame).unwrap()
    };
    let budget = SessionBudget {
        model: baozi_model::ModelBudget::default().with_max_recipe_bytes(256),
        ..Default::default()
    };
    let session = Session::new(MemoryStore::new()).with_budget(budget.clone());
    let escaped_request = request(&raw);
    let literal = serde_json::to_string(&format!("bzi 1\n# é€😀\t\\\"{escaped}")).unwrap();
    assert_eq!(
        session.intent_digest(&escaped_request).unwrap(),
        session.intent_digest(&request(&literal)).unwrap(),
    );
    let SessionRequest::Edit(edit) = escaped_request else {
        unreachable!()
    };
    crate::edit::apply_ops(None, &edit.ops, &budget, None).unwrap();

    // RawValue accepts an unpaired surrogate lexeme, but decoding would reject it.
    // The byte limit is already exceeded by the prefix before decoding reaches it.
    let oversized = format!(r#"{}x\ud800""#, &raw[..raw.len() - 1]);
    let oversized_request = request(&oversized);
    let error = session.intent_digest(&oversized_request).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    let SessionRequest::Edit(edit) = oversized_request else {
        unreachable!()
    };
    let error = crate::edit::apply_ops(None, &edit.ops, &budget, None).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
}

#[test]
fn bzi_normalization_preserves_raw_json_recipes_in_the_same_batch() {
    let session = Session::new(MemoryStore::new());
    let request = |source, object| {
        let frame = format!(
            r#"{{"tool":"edit","request_id":"mixed","expected_head":"force_latest","ops":[{{"op":"replace_recipe","recipe":{source}}},{{"op":"replace_recipe","recipe":{object}}}]}}"#
        );
        serde_json::from_str(&frame).unwrap()
    };
    let object = r#"{"schema_version":1}"#;
    let digest = session
        .intent_digest(&request(r#""bzi 1\n""#, object))
        .unwrap();
    assert_eq!(
        digest,
        session
            .intent_digest(&request(r#""bzi 1\u000a""#, object))
            .unwrap()
    );
    assert_ne!(
        digest,
        session
            .intent_digest(&request(r#""bzi 1\u000a""#, r#"{ "schema_version":1}"#))
            .unwrap()
    );
}

#[test]
fn resolved_non_capture_binding_is_checked_on_replay() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    assert!(
        session
            .execute_json(M5_REQUEST, &control)
            .unwrap()
            .committed
    );
    let apply = |name: &str| {
        let binding = DiskRecipeBinding {
            entry: name.into(),
            fingerprint: String::new(),
            params: vec![],
            module_paths: vec![],
            written_paths: vec![],
        };
        session.execute_edit_with_baseline_plan(
            EditRequest::new("bound", ExpectedHead::ForceLatest, vec![]),
            &control,
            false,
            |_| {
                Ok(BaselineEditPlan::new(
                    vec![EditOp::SetName {
                        name: Some("model".into()),
                    }],
                    None,
                )
                .with_disk_recipe(Some(binding.clone())))
            },
        )
    };
    assert!(apply("a.bzi").unwrap().committed);
    assert!(apply("a.bzi").unwrap().replayed);
    assert_eq!(
        apply("b.bzi").unwrap_err().kind,
        SessionErrorKind::IdempotencyConflict
    );
}
