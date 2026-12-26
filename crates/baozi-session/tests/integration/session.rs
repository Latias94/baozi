use baozi_session::*;
use serde_json::json;

#[path = "../support/session.rs"]
mod support;
use support::{apply, edit, history, raw, run};

#[test]
fn checkpoint_overwrite_and_commit_messages_are_atomic_intents() {
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.max_checkpoints = 1;
        session_budget
    });
    let control = SessionControl::default();
    let mut edit = match edit("write", ExpectedHead::ForceLatest, "A") {
        SessionRequest::Edit(edit) => edit,
        _ => unreachable!(),
    };
    edit.message = Some("first message".into());
    let first = session
        .execute(SessionRequest::Edit(edit.clone()), &control)
        .unwrap();
    assert_eq!(first.data["message"], "first message");
    assert!(
        session
            .execute(SessionRequest::Edit(edit.clone()), &control)
            .unwrap()
            .replayed
    );
    edit.message = Some("different".into());
    assert_eq!(
        session
            .execute(SessionRequest::Edit(edit), &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::IdempotencyConflict
    );
    history(
        &session,
        json!({"action":"checkpoint_create", "name":"mark", "request_id":"create"}),
    );
    let second = apply(&session, "second", "B");
    let replaced = history(
        &session,
        json!({"action":"checkpoint_create", "name":"mark", "request_id":"replace", "overwrite":true, "note":"updated"}),
    );
    assert_eq!(replaced.head.commit_seq, second.head.commit_seq + 1);
    let error = session.execute_json(r#"{"tool":"history", "action":"checkpoint_create", "name":"mark", "request_id":"replace", "expected_head":"force_latest"}"#, &control).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::IdempotencyConflict);
    let list = run(
        &session,
        json!({"tool":"history", "action":"checkpoint_list"}),
    );
    assert_eq!(
        list.data["checkpoints"]["mark"]["commit_seq"],
        second.head.commit_seq
    );
    assert_eq!(list.data["checkpoints"]["mark"]["note"], "updated");
    history(
        &session,
        json!({"action":"undo", "request_id":"undo", "message":"undo second"}),
    );
    history(
        &session,
        json!({"action":"rollback", "request_id":"restore", "target": {"checkpoint":"mark"}, "message":"back to mark"}),
    );
    let log = run(&session, json!({"tool":"history", "action":"log"}));
    assert_eq!(log.data["commits"][0]["message"], "back to mark");
    assert_eq!(log.data["commits"][1]["message"], "undo second");
    assert_eq!(log.data["commits"][5]["message"], "first message");
}

#[test]
fn physical_sequence_prevents_aba_and_undo_crosses_checkpoints_to_genesis() {
    let session = Session::new(MemoryStore::new());
    let genesis = session.head(&SessionControl::default()).unwrap();
    let a = apply(&session, "apply-a", "A");
    let checkpoint = history(
        &session,
        json!({"action": "checkpoint_create", "name": "a", "note": "first", "request_id": "check-a"}),
    );
    assert_eq!(a.head.recipe_rev, checkpoint.head.recipe_rev);
    let b = apply(&session, "apply-b", "B");
    history(
        &session,
        json!({"action": "checkpoint_create", "name": "b", "request_id": "check-b"}),
    );
    let c = apply(&session, "apply-c", "C");
    history(
        &session,
        json!({"action": "checkpoint_delete", "name": "b", "request_id": "delete-b"}),
    );
    let undo_b = history(&session, json!({"action": "undo", "request_id": "undo-c"}));
    let undo_a = history(&session, json!({"action": "undo", "request_id": "undo-b"}));
    let undo_empty = history(&session, json!({"action": "undo", "request_id": "undo-a"}));
    assert_eq!(undo_b.head.recipe_rev, b.head.recipe_rev);
    assert_eq!(undo_a.head.recipe_rev, a.head.recipe_rev);
    assert_eq!(undo_empty.head.recipe_rev, genesis.recipe_rev);
    assert!(undo_empty.head.commit_seq > c.head.commit_seq);
    let stale = session
        .execute(
            edit("stale", genesis.expected(), "D"),
            &SessionControl::default(),
        )
        .unwrap_err();
    assert_eq!(stale.kind, SessionErrorKind::HeadConflict);
    let no_undo = session
        .execute(
            SessionRequest::History(HistoryRequest::Undo {
                request_id: "past-genesis".into(),
                expected_head: undo_empty.head.expected(),
                message: None,
            }),
            &SessionControl::default(),
        )
        .unwrap_err();
    assert_eq!(no_undo.kind, SessionErrorKind::NotFound);
    let parsed: ExpectedHead = format!(
        "{}:{}:none",
        undo_empty.head.store_instance_id, undo_empty.head.commit_seq
    )
    .parse()
    .unwrap();
    let d = session
        .execute(
            edit("after-genesis", parsed, "D"),
            &SessionControl::default(),
        )
        .unwrap();
    assert!(d.committed);
    let list = run(
        &session,
        json!({"tool": "history", "action": "checkpoint_list"}),
    );
    assert_eq!(
        list.data["checkpoints"]["a"]["commit_seq"],
        a.head.commit_seq
    );
    assert!(list.data["checkpoints"].get("b").is_none());
}

#[test]
fn rollback_can_be_undone_including_when_its_source_was_empty() {
    let session = Session::new(MemoryStore::new());
    let a = apply(&session, "first", "A");
    let b = apply(&session, "second", "B");
    let rollback = history(
        &session,
        json!({"action": "rollback", "request_id": "rollback-a", "target": {"commit": a.head.head_commit} }),
    );
    assert_eq!(rollback.head.recipe_rev, a.head.recipe_rev);
    let restored = history(
        &session,
        json!({"action": "undo", "request_id": "undo-rollback"}),
    );
    assert_eq!(restored.head.recipe_rev, b.head.recipe_rev);
    history(
        &session,
        json!({"action": "rollback", "request_id": "empty", "target": "genesis"}),
    );
    history(
        &session,
        json!({"action": "rollback", "request_id": "back-to-a", "target": {"commit": a.head.head_commit} }),
    );
    let empty = history(
        &session,
        json!({"action": "undo", "request_id": "undo-back-to-a"}),
    );
    assert_eq!(empty.head.recipe_rev, None);
    let restored = history(
        &session,
        json!({"action": "undo", "request_id": "undo-empty"}),
    );
    assert_eq!(restored.head.recipe_rev, b.head.recipe_rev);
}

#[test]
fn idempotency_precedes_stale_cas_and_retention_uses_commit_sequence() {
    let session = Session::new(MemoryStore::new()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.max_retained_receipts = 1;
        session_budget.max_idempotency_tombstones = 2;
        session_budget
    });
    let control = SessionControl::default();
    let initial = session.head(&control).unwrap();
    let first = edit("zzz", initial.expected(), "first");
    let receipt = session.execute(first.clone(), &control).unwrap();
    let copied = session.execute(first.clone(), &control).unwrap();
    assert!(copied.replayed);
    assert_eq!(copied.head, receipt.head);
    assert!(copied.current_head.is_none());
    let conflict = session
        .execute(edit("zzz", initial.expected(), "other"), &control)
        .unwrap_err();
    assert_eq!(conflict.kind, SessionErrorKind::IdempotencyConflict);
    for id in ["aaa", "mmm"] {
        apply(&session, id, id);
    }
    let expired = session.execute(first.clone(), &control).unwrap_err();
    assert_eq!(expired.kind, SessionErrorKind::IdempotencyExpired);
    assert_eq!(expired.original_commit_seq, Some(receipt.head.commit_seq));
    assert_eq!(expired.original_commit_id, receipt.head.head_commit);
    apply(&session, "bbb", "fourth");
    assert_eq!(
        session.execute(first, &control).unwrap_err().kind,
        SessionErrorKind::HeadConflict
    );
    let overwritten = session
        .execute(edit("aaa", ExpectedHead::ForceLatest, "other"), &control)
        .unwrap_err();
    assert_eq!(overwritten.kind, SessionErrorKind::IdempotencyConflict);
}

#[test]
fn force_latest_replay_retains_original_head_and_intent() {
    let session = Session::new(MemoryStore::new());
    let result = apply(&session, "first", "original");
    let later = apply(&session, "second", "newer");
    let replay = apply(&session, "first", "original");
    assert!(replay.committed && replay.replayed);
    assert_eq!(replay.head, result.head);
    assert_eq!(replay.current_head, Some(later.head));
}

#[test]
fn replacement_embedded_in_full_request_keeps_duplicate_keys_and_decimal_lexemes() {
    let session = Session::new(MemoryStore::new());
    let wrap = |recipe| {
        format!(
            r#"{{"tool":"edit","request_id":"recipe","expected_head":"force_latest","ops":[{{"op":"replace_recipe","recipe":{recipe}}}]}}"#
        )
    };
    let control = SessionControl::default();
    let rejected = session
        .execute_json(
            &wrap(r#"{"schema_version":1,"schema_version":1}"#),
            &control,
        )
        .unwrap();
    assert!(rejected.rejected());
    assert!(!rejected.committed);
    assert_eq!(rejected.gate_failures[0].code, "invalid_recipe");
    let valid = wrap(
        r#"{"schema_version":1,"defs":{"b":{"op":"box","size":[{"$expr":"1.0000000000000002"},2,2]}},"roots":[{"source":"b"}]}"#,
    );
    let result = session.execute_json(&valid, &control).unwrap();
    assert!(result.committed, "{:?}", result.gate_failures);
    let inspect = run(&session, json!({"tool": "query", "action": "inspect"}));
    let canonical = inspect.data["revision"]["recipe_canonical_json"]
        .as_str()
        .unwrap();
    assert!(canonical.contains("1.0000000000000002"));
    assert!(
        inspect.data["revision"]["template_source_json"]
            .as_str()
            .unwrap()
            .contains(r#""$expr""#)
    );
    let replaced_lexeme = valid.replace("1.0000000000000002", "1.00000000000000020");
    assert_eq!(
        session
            .execute_json(&replaced_lexeme, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::IdempotencyConflict
    );
}

#[test]
fn artifact_reads_are_chunked_and_pins_survive_gc_until_recreation() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let prior = apply(&session, "base", "model");
    let build = run(
        &session,
        json!({"tool": "build", "checkout_recipe": {"filename": "part.bzi"}}),
    );
    assert!(!build.committed);
    assert_eq!(build.head, prior.head);
    let artifact = &build.artifacts[0];
    session.gc(&control).unwrap();
    let read = |offset, max_bytes| {
        session.execute(
            SessionRequest::Query(QueryKind::ReadArtifact {
                store_instance_id: artifact.store_instance_id.clone(),
                artifact_id: artifact.artifact_id.clone(),
                offset,
                max_bytes,
            }),
            &control,
        )
    };
    let first = read(0, 3).unwrap().artifact_chunk.unwrap();
    assert_eq!(first.data_base64, "eyJh");
    assert!(!first.eof);
    assert_eq!(
        read(3, 1).unwrap().artifact_chunk.unwrap().data_base64,
        "bg=="
    );
    assert_eq!(first.total_bytes, artifact.byte_len);
    assert_eq!(first.sha256, artifact.sha256);
    let end = read(artifact.byte_len, 1).unwrap().artifact_chunk.unwrap();
    assert!(end.eof && end.data_base64.is_empty());
    assert_eq!(
        read(0, 4 * 1024 * 1024 + 1).unwrap_err().kind,
        SessionErrorKind::InvalidRequest
    );
    assert_eq!(
        read(artifact.byte_len + 1, 1).unwrap_err().kind,
        SessionErrorKind::InvalidRequest
    );
    let recovery = session.recover(true, &control).unwrap();
    assert_ne!(
        recovery.head.store_instance_id,
        prior.head.store_instance_id
    );
    assert_eq!(recovery.head.recipe_rev, prior.head.recipe_rev);
    assert_eq!(
        read(0, 1).unwrap_err().kind,
        SessionErrorKind::StoreInstanceMismatch
    );
    assert_eq!(
        session
            .execute(edit("fresh", prior.head.expected(), "new"), &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreInstanceMismatch
    );
    let fresh = apply(&session, "base", "model");
    assert!(!fresh.replayed);
    assert_eq!(fresh.head.commit_seq, prior.head.commit_seq + 1);
    session.gc(&control).unwrap();
}

#[test]
fn read_only_authorization_precedes_model_work_and_build_pins() {
    let session = Session::new(MemoryStore::new());
    let mut control = SessionControl::default();
    control.read_only = true;
    assert_eq!(
        session
            .execute(edit("locked", ExpectedHead::ForceLatest, "x"), &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::ReadOnly
    );
    let request = SessionRequest::Build({
        let mut build_request = BuildRequest::default();
        build_request.checkout_recipe = Some(CheckoutRecipeSpec {
            filename: "part.bzi".into(),
            template: false,
            asset_lock_filename: None,
            format: Default::default(),
        });
        build_request
    });
    assert_eq!(
        session.execute(request, &control).unwrap_err().kind,
        SessionErrorKind::ReadOnly
    );
    assert_eq!(
        session.recover(true, &control).unwrap_err().kind,
        SessionErrorKind::ReadOnly
    );
    assert_eq!(session.head(&control).unwrap().commit_seq, 0);
}

#[test]
fn typed_params_and_profile_float_bits_participate_in_request_conflict() {
    use baozi_model::recipe::ParamValue;
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let params = |value| {
        let data = raw(
            r#"{"schema_version":1,"params":{"segments":{"type":"uint","default":4}},"defs":{"c":{"op":"cylinder","height":1,"radius_bottom":1,"radius_top":1,"segments":{"$param":"segments"}}},"roots":[{"source":"c"}]}"#,
        );
        SessionRequest::Edit(EditRequest::new(
            "params",
            ExpectedHead::ForceLatest,
            vec![EditOp::ReplaceRecipe {
                recipe: data,
                refresh_assets: false,
                params: [("segments".into(), value)].into(),
            }],
        ))
    };
    assert!(
        session
            .execute(params(ParamValue::Uint(8)), &control)
            .unwrap()
            .committed
    );
    assert_eq!(
        session
            .execute(params(ParamValue::Int(8)), &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::IdempotencyConflict
    );
    let profile = |angle| {
        let mut profile = CompileProfile::default();
        profile.smooth_angle_deg = angle;
        SessionRequest::Edit(EditRequest::new(
            "profile",
            ExpectedHead::ForceLatest,
            vec![EditOp::SetCompileProfile { profile }],
        ))
    };
    assert!(session.execute(profile(-0.0), &control).unwrap().committed);
    assert_eq!(
        session.execute(profile(0.0), &control).unwrap_err().kind,
        SessionErrorKind::IdempotencyConflict
    );
}

#[test]
fn strict_gltf_policy_schema_and_lenient_validation_agree() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let described = run(
        &session,
        json!({"tool":"query","action":"describe","op":"edit"}),
    );
    assert_eq!(
        described.data["tools"][0]["schema"]["properties"]["import_policy"]["anyOf"][0]["properties"]
            ["gltf_strict_preset"]["anyOf"][0]["enum"],
        json!(["khronos_validator", "exact"])
    );
    for preset in ["khronos_validator", "exact"] {
        let request = json!({
            "tool":"edit", "request_id":"invalid-preset", "expected_head":"force_latest",
            "ops":[{"op":"replace_recipe","recipe":{"schema_version":1}}],
            "import_policy":{"strict":false,"gltf_strict_preset":preset}
        });
        let error = session
            .execute_json(&request.to_string(), &control)
            .unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
        assert!(error.message.contains("gltf_strict_preset"));
    }
    assert_eq!(session.head(&control).unwrap().commit_seq, 0);
}

#[test]
fn switching_gltf_strict_presets_resets_audit_without_changing_build_identity() {
    use baozi_core::Scene;
    use baozi_eval::ContactMatingExemption;
    use baozi_import::Diagnostic;

    struct AuditHost {
        incomplete: bool,
    }
    impl SessionHost for AuditHost {
        fn condition_scene(
            &self,
            _: &mut Scene,
            _: &DeliverySpec,
            _: &mut Vec<ContactMatingExemption>,
            _: &SessionControl,
        ) -> Result<HostDiagnostics, SessionError> {
            Ok(HostDiagnostics {
                diagnostics: vec![Diagnostic::warning("fixture.audit", "An existing warning")],
                diagnostics_truncated: self.incomplete,
                ..HostDiagnostics::default()
            })
        }
    }

    let control = SessionControl::default();
    for (incomplete, reset_mode) in [(false, DeltaMode::Full), (true, DeltaMode::Partial)] {
        let session = Session::new(MemoryStore::new()).with_host(AuditHost { incomplete });
        let apply = |id, gltf_strict_preset| {
            let SessionRequest::Edit(mut request) = edit(id, ExpectedHead::ForceLatest, "Block")
            else {
                unreachable!();
            };
            request.verify.strict = false;
            request.import_policy = Some({
                let mut import_policy_record = ImportPolicyRecord::default();
                import_policy_record.strict = true;
                import_policy_record.gltf_strict_preset = Some(gltf_strict_preset);
                import_policy_record
            });
            let receipt = session
                .execute(SessionRequest::Edit(request), &control)
                .unwrap();
            assert!(receipt.committed, "{:?}", receipt.gate_failures);
            receipt
        };
        let exact = apply("exact", GltfStrictPresetRecord::Exact);
        let khronos = apply("khronos", GltfStrictPresetRecord::KhronosValidator);
        let same = apply("same", GltfStrictPresetRecord::KhronosValidator);
        let exact_again = apply("exact-again", GltfStrictPresetRecord::Exact);

        assert_ne!(exact.audit_profile_key, khronos.audit_profile_key);
        assert_eq!(khronos.audit_profile_key, same.audit_profile_key);
        assert_eq!(exact.audit_profile_key, exact_again.audit_profile_key);
        assert!(exact.build_key.is_some());
        for switched in [khronos, exact_again] {
            assert_eq!(switched.build_key, exact.build_key);
            assert_eq!(switched.delta_mode, reset_mode);
            assert_eq!(switched.finding_set_complete, !incomplete);
            assert_eq!(switched.new_findings, exact.new_findings);
            assert!(
                switched
                    .new_findings
                    .iter()
                    .any(|finding| finding.code == "fixture.audit")
            );
            assert!(switched.changed_findings.is_empty());
            assert_eq!(switched.resolved_count, 0);
            assert!(switched.changed_parts.unwrap().assets.import_policy_changed);
        }
        if !incomplete {
            assert_eq!(same.delta_mode, DeltaMode::Delta);
            assert!(same.new_findings.is_empty());
        }
    }
}
