use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::edit::apply_ops;
use crate::history::ReceiptIndex;
use crate::{CommitAction, CommitRecord, EditOp, Session, SessionHead, UndoTarget};

use super::*;

type ImportSettings = (ImportMode, Option<GltfStrictPreset>);

#[derive(Clone, Default)]
struct PresetHost {
    imports: Arc<Mutex<Vec<ImportSettings>>>,
}

impl SessionHost for PresetHost {
    fn supports_import_format(&self, id: &str) -> bool {
        id == "fixture"
    }

    fn import_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<HostImport, ImportError> {
        let preset = options.option::<GltfStrictPreset>().copied();
        self.imports.lock().unwrap().push((options.mode(), preset));
        Ok(basic_import(io, path, options))
    }
}

fn seed_legacy_strict_revision(
    fixture: &Fixture,
    template: &Value,
    ingest: &AssetIngest,
) -> (SessionHead, ImportPolicyRecord) {
    let op: EditOp =
        serde_json::from_str(&json!({"op":"replace_recipe", "recipe":template}).to_string())
            .unwrap();
    let candidate = apply_ops(None, &[op], &fixture.budget, None).unwrap();
    let assets = fixture
        .prepare(&candidate.recipe, None, Some(ingest), &Host(basic_import))
        .unwrap();
    let mut policy: ImportPolicyRecord = serde_json::from_str(r#"{"strict":true}"#).unwrap();
    policy.record_formats(&assets.lock);
    let revision = candidate.finish(assets.lock, policy.clone()).unwrap();
    let bytes = serde_json::to_vec(&serde_json::json!({
        "revision": revision,
        "input_protection": assets.input_protection,
    }))
    .unwrap();
    assert!(
        !std::str::from_utf8(&bytes)
            .unwrap()
            .contains("gltf_strict_preset")
    );

    let store = fixture.store.maint(false, &fixture.control).unwrap();
    let guard = store.commit(true, &fixture.control).unwrap();
    let mut head = guard.read_head().unwrap();
    let mut index = ReceiptIndex::load(&store, &head).unwrap();
    head.public.recipe_rev = Some(store.put_object(ObjectKind::RecipeRev, &bytes).unwrap());
    head.public.commit_seq = 1;
    let commit = CommitRecord {
        store_instance_id: head.public.store_instance_id.clone(),
        commit_seq: head.public.commit_seq,
        parent_commit: None,
        undo_target: Some(UndoTarget::Genesis),
        recipe_rev: head.public.recipe_rev.clone(),
        input_protection: None,
        workspace: None,
        binding_intent: None,
        action: CommitAction::Edit,
        artifacts: Vec::new(),
        build_key: None,
        message: None,
        audit: None,
    };
    head.public.head_commit = Some(store.put_json(ObjectKind::Commit, &commit).unwrap());
    index.bind(&head.public);
    head.receipt_index_object = Some(store.put_json(ObjectKind::ReceiptIndex, &index).unwrap());
    guard.write_head(&head).unwrap();
    (head.public, policy)
}

#[test]
fn legacy_strict_asset_policy_survives_replay_and_inherited_edits() {
    let fixture = Fixture::default();
    let template = json!({
        "schema_version":1, "params":{"width":{"type":"float","default":1.0}},
        "defs":{
            "external":{"op":"external_part","logical_ref":"main.mesh"},
            "block":{"op":"box","size":[{"$param":"width"},1,1]}
        },
        "roots":[{"source":"block"}]
    });
    let ingest = inline(&[("main.mesh", b"asset bytes")]);
    let (head, legacy_policy) = seed_legacy_strict_revision(&fixture, &template, &ingest);
    let host = PresetHost::default();
    let session = Session::new(fixture.store.clone()).with_host(host.clone());
    let run = |request: Value, control: &SessionControl, preset| {
        let receipt = session.execute_json(&request.to_string(), control).unwrap();
        assert!(!receipt.rejected(), "{:?}", receipt.gate_failures);
        assert_eq!(
            std::mem::take(&mut *host.imports.lock().unwrap()),
            [(ImportMode::Strict, Some(preset))]
        );
        receipt
    };
    let policy = || {
        let receipt = session
            .execute_json(r#"{"tool":"query","action":"inspect"}"#, &fixture.control)
            .unwrap();
        receipt.data["revision"]["import_policy"].clone()
    };
    let expected_policy = serde_json::to_value(&legacy_policy).unwrap();
    let build = json!({"tool":"build","revision":{"commit":head.head_commit},"lint":{}});
    let original = run(build.clone(), &fixture.control, GltfStrictPreset::Exact);
    assert!(original.build_key.is_some());

    let edit =
        |id, op| json!({"tool":"edit","request_id":id,"expected_head":"force_latest","ops":[op]});
    for (id, op) in [
        (
            "param",
            json!({"op":"set_param","name":"width","value":2.0}),
        ),
        ("replace", json!({"op":"replace_recipe","recipe":template})),
    ] {
        let receipt = run(edit(id, op), &fixture.control, GltfStrictPreset::Exact);
        assert!(receipt.committed);
        assert_eq!(policy(), expected_policy);
    }

    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::write(root.join("main.mesh"), b"refreshed bytes").unwrap();
        let control = SessionControl {
            asset_root: Some(root),
            ..fixture.control.clone()
        };
        let receipt = run(
            edit(
                "refresh",
                json!({"op":"replace_recipe","recipe":template,"refresh_assets":true}),
            ),
            &control,
            GltfStrictPreset::Exact,
        );
        assert!(receipt.committed);
        assert_eq!(
            receipt.changed_parts.unwrap().assets.scopes.modified,
            ["main.mesh"]
        );
        assert_eq!(policy(), expected_policy);
    }

    let mut fresh = edit("fresh-strict", json!({"op":"set_name","name":"new strict"}));
    fresh["import_policy"] = json!({"strict":true});
    let committed = run(fresh, &fixture.control, GltfStrictPreset::KhronosValidator);
    assert!(committed.committed);
    assert_eq!(policy()["gltf_strict_preset"], "khronos_validator");
    let historical = run(build, &fixture.control, GltfStrictPreset::Exact);
    assert_eq!(historical.build_key, original.build_key);
    assert_eq!(historical.audit_profile_key, original.audit_profile_key);
}
