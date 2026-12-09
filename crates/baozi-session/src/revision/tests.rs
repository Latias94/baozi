use baozi_model::recipe::ParamValue;
use serde_json::json;

use crate::edit::{
    apply_ops,
    tests::{revision, run},
};
use crate::{EditOp, LockedAsset, LockedFileEntry, LockedFileStatus, SessionBudget};

use super::*;

#[test]
fn revision_preserves_supplied_variants_and_checkout_replays_declared_values() {
    let original = revision(json!([{"op":"replace_recipe","recipe":{
        "schema_version":1,
        "params": {
            "seed":{"type":"uint","default":0}, "other_seed":{"type":"uint","default":0},
            "width":{"type":"float","default":1.0}
        },
        "defs":{"body":{"op":"box","size":[{"$param":"width"},1,1]}}
    }, "params":{"seed":1,"width":2.125}}]));
    let rev = apply_ops(
        Some(&original),
        &[EditOp::SetParam {
            name: "other_seed".into(),
            value: ParamValue::Uint(2),
        }],
        &SessionBudget::default(),
        None,
    )
    .unwrap()
    .finish(Default::default(), Default::default())
    .unwrap();
    let encoded = serde_json::to_vec(&rev).unwrap();
    let stored: RecipeRevision = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(stored, rev);
    assert_eq!(stored.resolved_params["seed"], ParamValue::Uint(1));
    assert_eq!(stored.param_overrides["seed"], ParamValue::Int(1));
    assert_eq!(stored.param_overrides["other_seed"], ParamValue::Uint(2));
    assert_eq!(stored.param_overrides["width"], ParamValue::Float(2.125));
    assert_eq!(
        stored
            .recipe(&ModelBudget::default())
            .unwrap()
            .digest()
            .unwrap(),
        stored.recipe_digest
    );
    let checkout: serde_json::Value =
        serde_json::from_slice(&stored.checkout(true).unwrap()).unwrap();
    assert_eq!(checkout["param_overrides"]["seed"], 1);
    assert_eq!(
        checkout["param_overrides"]["other_seed"],
        json!({"kind":"uint","value":2})
    );
    let replayed = revision(
        json!([{"op":"replace_recipe","recipe":checkout["template_json"],"params":checkout["param_overrides"]}]),
    );
    assert_eq!(replayed.resolved_params, rev.resolved_params);
    assert_eq!(replayed.recipe_digest, rev.recipe_digest);
    assert_eq!(replayed.param_overrides, rev.param_overrides);
    assert_eq!(replayed, rev);
}

#[test]
fn compile_profile_and_stored_parameter_floats_roundtrip_bitwise() {
    let expected = 0.967_668_123_640_407_3_f64;
    let profile: CompileProfile =
        serde_json::from_str(r#"{"smooth_angle_deg":0.9676681236404073458}"#).unwrap();
    assert_eq!(profile.smooth_angle_deg.to_bits(), expected.to_bits());
    assert_eq!(
        profile,
        CompileProfile {
            smooth_angle_deg: expected,
            ..CompileProfile::default()
        }
    );
    assert_eq!(
        serde_json::from_value::<CompileProfile>(json!({"smooth_angle_deg":expected})).unwrap(),
        profile
    );
    for invalid in ["null", "\"12\"", "1e999"] {
        assert!(
            serde_json::from_str::<CompileProfile>(&format!(r#"{{"smooth_angle_deg":{invalid}}}"#))
                .is_err()
        );
    }

    let ops: Vec<EditOp> = serde_json::from_str(r#"[
        {"op":"replace_recipe","recipe":{"schema_version":1,"params":{"x":{"type":"float","default":0.0}}},"params":{"x":0.9676681236404073458}},
        {"op":"set_compile_profile","profile":{"smooth_angle_deg":0.9676681236404073458}}
    ]"#).unwrap();
    let rev = apply_ops(None, &ops, &SessionBudget::default(), None)
        .unwrap()
        .finish(Default::default(), Default::default())
        .unwrap();
    let stored: RecipeRevision =
        serde_json::from_slice(&serde_json::to_vec(&rev).unwrap()).unwrap();
    assert_eq!(stored.compile_profile, profile);
    assert_eq!(stored.param_overrides["x"], ParamValue::Float(expected));
    assert_eq!(stored.resolved_params["x"], ParamValue::Float(expected));
    let change: ParamChange = serde_json::from_str(
        r#"{"before":null,"after":{"value":0.9676681236404073458,"kind":"float"}}"#,
    )
    .unwrap();
    assert_eq!(change.after, Some(ParamValue::Float(expected)));
}

#[test]
fn diff_detects_metadata_only_edits_and_typed_override_changes() {
    let plain = revision(json!([{"op":"replace_recipe","recipe":{"schema_version":1}}]));
    let named = run(json!([{"op":"set_name","name":"display"}]), Some(&plain))
        .unwrap()
        .finish(Default::default(), Default::default())
        .unwrap();
    let budget = ModelBudget::default();
    assert_eq!(
        ChangedParts::between(Some(&plain), Some(&named), &budget).unwrap(),
        ChangedParts {
            name_changed: true,
            ..ChangedParts::default()
        }
    );

    let template = |expression: &str| {
        revision(json!([{"op":"replace_recipe","recipe":{
            "schema_version":1,"params":{"n":{"type":"uint","default":1}},
            "defs":{"body":{"op":"box","size":[{"$expr":expression},1,1]}}
        }}]))
    };
    let old = template("n * 1");
    let new = template("n + (n - 1)");
    assert_eq!(old.recipe_digest, new.recipe_digest);
    assert_eq!(
        ChangedParts::between(Some(&old), Some(&new), &budget).unwrap(),
        ChangedParts {
            template_changed: true,
            ..ChangedParts::default()
        }
    );

    let new = run(json!([{"op":"set_param","name":"n","value":1}]), Some(&old))
        .unwrap()
        .finish(Default::default(), Default::default())
        .unwrap();
    let parts = ChangedParts::between(Some(&old), Some(&new), &budget).unwrap();
    assert!(parts.params.resolved.is_empty());
    assert_eq!(parts.params.overrides["n"].after, Some(ParamValue::Int(1)));
    let decoded: ChangedParts =
        serde_json::from_slice(&serde_json::to_vec(&parts).unwrap()).unwrap();
    assert_eq!(parts, decoded);
}

#[test]
fn diff_reports_signed_zero_only_in_the_supplied_override() {
    let old = revision(json!([{"op":"replace_recipe","recipe":{
        "schema_version":1,"params":{"x":{"type":"float","default":0.0}}
    }, "params":{"x":0.0}}]));
    let new = run(
        json!([{"op":"set_param","name":"x","value":-0.0}]),
        Some(&old),
    )
    .unwrap()
    .finish(Default::default(), Default::default())
    .unwrap();
    let parts = ChangedParts::between(Some(&old), Some(&new), &ModelBudget::default()).unwrap();
    assert!(parts.params.resolved.is_empty());
    let decoded: ChangedParts =
        serde_json::from_slice(&serde_json::to_vec(&parts).unwrap()).unwrap();
    let Some(ParamValue::Float(after)) = decoded.params.overrides["x"].after else {
        panic!("expected changed float")
    };
    assert_eq!(after.to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn diff_reports_asset_scopes_and_compile_identity_changes() {
    let old = revision(json!([{"op":"set_compile_profile","profile":{"smooth_angle_deg":0.0}}]));
    let mut new = old.clone();
    new.compile_profile.smooth_angle_deg = -0.0;
    new.import_policy.strict = true;
    new.asset_lock.assets.insert(
        "model.glb".into(),
        LockedAsset {
            format_id: "glb".into(),
            nested_format_ids: None,
            content_digest: "a".repeat(64),
            files: BTreeMap::from([(
                "model.glb".into(),
                LockedFileEntry {
                    status: LockedFileStatus::Missing,
                    byte_len: None,
                    sha256: None,
                    object_id: None,
                    model_dep_digest: None,
                },
            )]),
        },
    );
    let parts = ChangedParts::between(Some(&old), Some(&new), &ModelBudget::default()).unwrap();
    assert!(parts.profile_changed);
    assert!(parts.assets.import_policy_changed);
    assert_eq!(parts.assets.scopes.added, ["model.glb"]);
    assert!(!parts.is_empty());
    let options: CompileOptions = new.compile_profile.into();
    assert_eq!(options.smooth_angle_deg.to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn diff_compares_effective_gltf_strict_presets() {
    let mut legacy = revision(json!([{"op":"replace_recipe","recipe":{"schema_version":1}}]));
    legacy.import_policy.strict = true;
    let mut exact = legacy.clone();
    exact.import_policy.gltf_strict_preset = Some(GltfStrictPresetRecord::Exact);
    let mut khronos = legacy.clone();
    khronos.import_policy.gltf_strict_preset = Some(GltfStrictPresetRecord::KhronosValidator);
    let budget = ModelBudget::default();
    assert!(
        ChangedParts::between(Some(&legacy), Some(&exact), &budget)
            .unwrap()
            .is_empty()
    );
    assert!(
        ChangedParts::between(Some(&legacy), Some(&khronos), &budget)
            .unwrap()
            .assets
            .import_policy_changed
    );
}

#[test]
fn stored_recipe_digest_mismatch_has_a_corruption_error() {
    let mut rev = revision(json!([]));
    rev.recipe_digest = "0".repeat(64);
    assert_eq!(
        rev.recipe(&ModelBudget::default()).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
}

#[test]
fn diff_reports_a_changed_ingest_prefix_with_identical_asset_scopes() {
    let mut old = revision(json!([]));
    old.asset_lock.authorized_root_prefix = Some("one".into());
    let mut new = old.clone();
    new.asset_lock.authorized_root_prefix = Some("two".into());
    let parts = ChangedParts::between(Some(&old), Some(&new), &ModelBudget::default()).unwrap();
    assert_eq!(
        parts,
        ChangedParts {
            assets: AssetChanges {
                authorized_root_prefix_changed: true,
                ..AssetChanges::default()
            },
            ..ChangedParts::default()
        }
    );
    assert!(!parts.assets.is_empty());
    assert!(!parts.is_empty());
    let legacy: AssetChanges = serde_json::from_value(json!({
        "scopes": {"added": [], "removed": [], "modified": []},
        "import_policy_changed": false
    }))
    .unwrap();
    assert!(legacy.is_empty());
}

#[test]
fn import_policy_replaces_derived_requirements_and_keeps_explicit_overlaps() {
    let mut rev = revision(json!([]));
    rev.asset_lock.assets.insert(
        "assembly.urdf".into(),
        LockedAsset {
            format_id: "urdf".into(),
            nested_format_ids: Some(vec!["stl".into()]),
            content_digest: String::new(),
            files: BTreeMap::new(),
        },
    );
    rev.import_policy.required_formats = vec!["stl".into(), "custom".into()];
    rev.import_policy.record_formats(&rev.asset_lock);
    let stored: RecipeRevision =
        serde_json::from_slice(&serde_json::to_vec(&rev).unwrap()).unwrap();
    assert_eq!(
        stored.import_policy.required_formats,
        ["custom", "stl", "urdf"]
    );
    let mut inherited = stored.import_policy_for_edit();
    assert_eq!(inherited.explicit_required_formats, None);
    inherited.record_formats(&AssetLockManifest::default());
    assert_eq!(inherited.required_formats, ["custom", "stl"]);

    let explicit = stored;
    let mut legacy = rev;
    legacy.import_policy.explicit_required_formats = None;
    let encoded = serde_json::to_vec(&legacy).unwrap();
    let stored: RecipeRevision = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(serde_json::to_vec(&stored).unwrap(), encoded);
    assert_eq!(stored.import_policy_for_edit().required_formats, ["custom"]);
    let changed =
        ChangedParts::between(Some(&stored), Some(&explicit), &ModelBudget::default()).unwrap();
    assert!(changed.assets.scopes.is_empty());
    assert!(changed.assets.import_policy_changed);
    assert!(
        explicit
            .effective_import_policy()
            .equivalent_legacy_policy(&explicit.asset_lock)
            .is_none()
    );
}

#[test]
fn renaming_a_legacy_locked_revision_reuses_its_audit_snapshot() {
    use baozi_core::Scene;
    use baozi_import::{
        AssetHandle, AssetIo, AssetObservation, AssetPath, Diagnostic, ImportError, ImportOptions,
        ObservedAsset,
    };

    use crate::history::{ReceiptIndex, read_revision};
    use crate::{
        DeltaMode, HostImport, MemoryStore, ObjectKind, Session, SessionControl, SessionHost, Store,
    };

    struct AuditImportHost;
    impl SessionHost for AuditImportHost {
        fn supports_import_format(&self, id: &str) -> bool {
            matches!(id, "fixture" | "custom")
        }

        fn import_asset(
            &self,
            io: &dyn AssetIo,
            path: &AssetPath,
            options: &ImportOptions,
        ) -> Result<HostImport, ImportError> {
            assert_eq!(
                options.option::<GltfStrictPreset>(),
                Some(&GltfStrictPreset::Exact)
            );
            let AssetHandle::Bytes(bytes) = io.open(path).unwrap() else {
                panic!("expected immutable inline source bytes");
            };
            Ok(HostImport {
                scene: Scene::new(),
                format_id: "fixture".into(),
                nested_format_ids: Vec::new(),
                observed_assets: vec![ObservedAsset::new(
                    path.clone(),
                    AssetObservation::loaded(bytes.len() as u64),
                )],
                diagnostics: vec![Diagnostic::warning(
                    "fixture.observed",
                    "Asset was observed",
                )],
                diagnostics_truncated: false,
                max_dropped_diagnostic_severity: None,
            })
        }
    }

    let store: Store = MemoryStore::new().into();
    let control = SessionControl::default();
    let session = Session::new(store.clone()).with_host(AuditImportHost);
    let initial = session.execute_json(
        r#"{
            "tool":"edit", "request_id":"seed", "expected_head":"force_latest",
            "asset_ingest":{"files":{"source.mesh":[1,2,3]}},
            "import_policy":{"strict":true,"gltf_strict_preset":"exact","required_formats":["custom"]},
            "verify":{"strict":true},
            "ops":[{"op":"replace_recipe", "recipe":{"schema_version":1,"defs":{
                "raw":{"op":"external_part","logical_ref":"source.mesh"},
                "box":{"op":"box","size":[1,1,1]}
            },"roots":[{"source":"box"}]}}]
        }"#,
        &control,
    ).unwrap();
    assert!(initial.committed, "{:?}", initial.gate_failures);
    assert!(
        initial
            .new_findings
            .iter()
            .any(|finding| finding.code == "fixture.observed")
    );

    // With no lock, the explicit requirements serialize as the same union-only
    // policy that the older audit profile used for the locked revision.
    let union_only = r#"{
        "tool":"edit", "request_id":"union-only", "expected_head":"force_latest",
        "import_policy":{"strict":true,"gltf_strict_preset":"exact","required_formats":["custom","fixture"]},
        "verify":{"strict":true},
        "ops":[{"op":"replace_recipe", "recipe":{"schema_version":1}}]
    }"#;
    let historical_profile = Session::new(MemoryStore::new())
        .with_host(AuditImportHost)
        .execute_json(union_only, &control)
        .unwrap();
    assert!(historical_profile.committed);
    let legacy_key = historical_profile.audit_profile_key.unwrap();
    assert_ne!(
        initial.audit_profile_key.as_deref(),
        Some(legacy_key.as_str())
    );

    {
        let maintenance = store.maint(false, &control).unwrap();
        let guard = maintenance.commit(true, &control).unwrap();
        let mut head = guard.read_head().unwrap();
        let mut index = ReceiptIndex::load(&maintenance, &head).unwrap();
        let mut commit = head.commit(&maintenance).unwrap().unwrap();
        let mut revision = read_revision(&maintenance, commit.recipe_rev.as_deref())
            .unwrap()
            .unwrap();
        assert_eq!(
            revision.import_policy.required_formats,
            ["custom", "fixture"]
        );
        revision.import_policy.explicit_required_formats = None;
        revision.import_policy.gltf_strict_preset = None;
        let legacy_id = maintenance
            .put_json(ObjectKind::RecipeRev, &revision)
            .unwrap();
        let audit = commit.audit.as_mut().unwrap();
        audit.profile_key = legacy_key.clone();
        audit.recipe_rev = Some(legacy_id.clone());
        head.public.recipe_rev = Some(legacy_id.clone());
        commit.recipe_rev = Some(legacy_id);
        head.public.head_commit = Some(maintenance.put_json(ObjectKind::Commit, &commit).unwrap());
        index.entries.clear();
        index.bind(&head.public);
        head.receipt_index_object = Some(
            maintenance
                .put_json(ObjectKind::ReceiptIndex, &index)
                .unwrap(),
        );
        guard.write_head(&head).unwrap();
    }

    // Match the strict audit profile used by the edit that seeded the snapshot.
    let replay = session
        .execute_json(r#"{"tool":"build","lint":{"strict":true}}"#, &control)
        .unwrap();
    assert!(!replay.rejected(), "{:?}", replay.gate_failures);
    assert_eq!(replay.audit_profile_key, initial.audit_profile_key);

    let unrelated_policy = session
        .dry_run_execute(serde_json::from_str(union_only).unwrap(), &control)
        .unwrap();
    assert_eq!(
        unrelated_policy.audit_profile_key.as_deref(),
        Some(legacy_key.as_str())
    );
    assert_eq!(unrelated_policy.delta_mode, DeltaMode::Full);
    assert!(
        unrelated_policy
            .changed_parts
            .unwrap()
            .assets
            .import_policy_changed
    );

    let renamed = session
        .execute_json(
            r#"{
            "tool":"edit", "request_id":"rename", "expected_head":"force_latest",
            "verify":{"strict":true},
            "ops":[{"op":"set_name","name":"Renamed"}]
        }"#,
            &control,
        )
        .unwrap();
    assert!(renamed.committed, "{:?}", renamed.gate_failures);
    assert_eq!(renamed.audit_profile_key, replay.audit_profile_key);
    assert_eq!(renamed.delta_mode, DeltaMode::Delta);
    assert_eq!(renamed.resolved_count, 0);
    assert!(renamed.new_findings.is_empty() && renamed.changed_findings.is_empty());
    assert_eq!(
        renamed.changed_parts.unwrap(),
        ChangedParts {
            name_changed: true,
            ..ChangedParts::default()
        }
    );
}
