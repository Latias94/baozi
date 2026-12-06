#![cfg(all(feature = "fs", not(target_family = "wasm")))]

use std::fs;

use baozi_session::*;
use serde_json::json;

#[allow(dead_code)]
#[path = "support/session.rs"]
mod support;
use support::{apply, edit, history, run};

#[test]
fn recreate_keeps_reachable_checkpoints_and_rejects_old_commit_ids() {
    let directory = tempfile::tempdir().unwrap();
    let control = SessionControl::default();
    let session = Session::new(FsStore::init(directory.path()).unwrap());
    let first = apply(&session, "first", "a");
    history(
        &session,
        json!({"action": "checkpoint_create", "name": "a", "request_id": "mark"}),
    );
    let second = apply(&session, "second", "b");
    let old = second.head.clone();
    let result = session.recover(true, &control).unwrap();
    assert!(result.recreated);
    assert_ne!(result.head.store_instance_id, old.store_instance_id);
    assert_ne!(result.head.head_commit, old.head_commit);
    assert_eq!(result.head.commit_seq, old.commit_seq);
    assert_eq!(result.head.recipe_rev, old.recipe_rev);
    let session = Session::new(FsStore::open(directory.path()).unwrap());
    let failure = session
        .execute(
            SessionRequest::History(HistoryRequest::Rollback {
                request_id: "old-id".into(),
                expected_head: ExpectedHead::ForceLatest,
                target: RevisionTarget::Commit(first.head.head_commit.unwrap()),
            }),
            &control,
        )
        .unwrap_err();
    assert_eq!(failure.kind, SessionErrorKind::NotFound);
    let recovered = history(
        &session,
        json!({"action": "rollback", "request_id": "rotate-checkpoint", "target": {"checkpoint": "a"}}),
    );
    assert_eq!(recovered.head.recipe_rev, first.head.recipe_rev);
    assert!(!apply(&session, "second", "b").replayed);
    let read_only = Session::new(FsStore::open_read_only(directory.path()).unwrap());
    assert_eq!(
        read_only
            .execute(
                edit("disallowed", ExpectedHead::ForceLatest, "locked"),
                &control
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::ReadOnly
    );
    assert!(read_only.head(&control).is_ok());
}

#[test]
fn replay_skips_conflicting_external_paths_and_delivery_is_retriable() {
    let directory = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(directory.path()).unwrap();
    let destination = root.join("output");
    fs::create_dir(&destination).unwrap();
    let conflicting = destination.join("model.bzi");
    let path = conflicting.clone();
    let store = FsStore::init(root.join("session")).unwrap();
    let faulting_store = store.clone().with_fault_injector(move |stage| {
        if stage == FaultPoint::AfterHeadCommitBeforeReturn {
            fs::write(&path, b"competing external writer")?;
        }
        Ok(())
    });
    let session = Session::new(faulting_store);
    let control = SessionControl {
        export_root: Some(root),
        ..SessionControl::default()
    };
    let mut request = match edit("generate", ExpectedHead::ForceLatest, "model") {
        SessionRequest::Edit(request) => request,
        _ => unreachable!(),
    };
    request.outputs.checkout_recipe = Some(CheckoutRecipeSpec {
        filename: "model.bzi".into(),
        template: false,
        asset_lock_filename: None,
    });
    let spec = MaterializeSpec {
        output_dir: destination,
        overwrite: false,
    };
    request.materialize = Some(spec.clone());
    let receipt = session
        .execute(SessionRequest::Edit(request.clone()), &control)
        .unwrap();
    assert!(receipt.committed);
    let failed = receipt.materialization.unwrap();
    assert_eq!(failed.status, MaterializationStatus::Failed);
    assert_eq!(
        failed.error.unwrap().kind,
        SessionErrorKind::MaterializationConflict
    );
    assert_eq!(
        failed.files,
        [MaterializedFileStatus {
            filename: "model.bzi".into(),
            status: MaterializedFileOutcome::Skipped,
        }]
    );
    assert_eq!(
        fs::read(&conflicting).unwrap(),
        b"competing external writer"
    );
    let reopened = Session::new(FsStore::open(store.root()).unwrap());
    let replayed = reopened
        .execute(SessionRequest::Edit(request), &SessionControl::default())
        .unwrap();
    assert!(replayed.committed && replayed.replayed);
    assert!(replayed.materialization.is_none());
    assert_eq!(replayed.artifacts, receipt.artifacts);
    fs::remove_file(&conflicting).unwrap();
    for expected in [
        MaterializedFileOutcome::Written,
        MaterializedFileOutcome::AlreadyMatched,
    ] {
        let retried = reopened
            .execute(
                SessionRequest::Build(BuildRequest {
                    action: BuildAction::Materialize,
                    materialize: Some(spec.clone()),
                    ..BuildRequest::default()
                }),
                &control,
            )
            .unwrap();
        let report = retried.materialization.unwrap();
        assert_eq!(report.status, MaterializationStatus::Complete);
        assert_eq!(report.commit_seq, receipt.head.commit_seq);
        assert_eq!(report.files[0].status, expected);
    }
    assert!(serde_json::from_slice::<serde_json::Value>(&fs::read(conflicting).unwrap()).is_ok());
}

#[test]
fn session_directory_is_excluded_even_with_overwrite_when_staging_an_edit() {
    let directory = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(directory.path()).unwrap();
    let internal = root.join("session");
    let session = Session::new(FsStore::init(&internal).unwrap());
    let control = SessionControl {
        export_root: Some(root),
        ..SessionControl::default()
    };
    let request = json!({
        "tool": "edit", "request_id": "forbidden", "expected_head": "force_latest",
        "ops": [{"op": "replace_recipe", "recipe": {"schema_version": 1}}],
        "outputs": {"checkout_recipe": {"filename": "HEAD"}},
        "materialize": {"output_dir": internal, "overwrite": true},
    });
    let failure = session
        .execute_json(&request.to_string(), &control)
        .unwrap_err();
    assert_eq!(failure.kind, SessionErrorKind::PathExcluded);
    let status = run(&session, json!({"tool": "history", "action": "status"}));
    assert_eq!(status.head.commit_seq, 0);
}

#[test]
fn retained_artifacts_still_protect_inputs_of_their_original_revisions() {
    use baozi_import::{
        AssetHandle, AssetIo, AssetObservation, AssetPath, ImportError, ImportOptions,
        ObservedAsset,
    };

    struct OpaqueImporter;
    impl SessionHost for OpaqueImporter {
        fn supports_import_format(&self, id: &str) -> bool {
            id == "opaque"
        }

        fn import_asset(
            &self,
            io: &dyn AssetIo,
            path: &AssetPath,
            _: &ImportOptions,
        ) -> Result<HostImport, ImportError> {
            let AssetHandle::Bytes(bytes) = io.open(path).unwrap() else {
                unreachable!()
            };
            Ok(HostImport {
                scene: baozi_core::Scene::new(),
                format_id: "opaque".into(),
                observed_assets: vec![ObservedAsset::new(
                    path.clone(),
                    AssetObservation::loaded(bytes.len() as u64),
                )],
                diagnostics: Vec::new(),
                diagnostics_truncated: false,
                max_dropped_diagnostic_severity: None,
            })
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(directory.path()).unwrap();
    for path in ["model.bzi", "lock.json"] {
        fs::write(root.join(path), b"protected source").unwrap();
    }
    let control = SessionControl {
        asset_root: Some(root.clone()),
        export_root: Some(root.clone()),
        ..SessionControl::default()
    };
    let session_path = root.join("session");
    let session = Session::new(FsStore::init(&session_path).unwrap()).with_host(OpaqueImporter);
    let committed = session
        .execute_json(
            r#"{
        "tool":"edit","request_id":"asset","expected_head":"force_latest",
        "ops":[{"op":"replace_recipe","recipe":{"schema_version":1,"defs":{
            "asset":{"op":"external_part","logical_ref":"model.bzi"},
            "another":{"op":"external_part","logical_ref":"lock.json"}
        }}}],
        "outputs":{"checkout_recipe":{"filename":"model.bzi"}}
    }"#,
            &control,
        )
        .unwrap();
    assert!(committed.committed, "{:?}", committed.gate_failures);
    let ephemeral = session
        .execute_json(
            r#"{
        "tool":"build","checkout_recipe":{"filename":"lock.json"}
    }"#,
            &control,
        )
        .unwrap();
    assert_eq!(ephemeral.artifacts.len(), 1);
    let current = apply(&session, "replace", "without-external");
    assert!(current.committed);
    let reopened = Session::new(FsStore::open(&session_path).unwrap());
    reopened.gc(&control).unwrap();
    for artifact in [&committed.artifacts[0], &ephemeral.artifacts[0]] {
        let error = reopened
            .execute(
                SessionRequest::Build(BuildRequest {
                    action: BuildAction::Materialize,
                    materialize: Some(MaterializeSpec {
                        output_dir: root.clone(),
                        overwrite: true,
                    }),
                    artifact_ids: vec![artifact.artifact_id.clone()],
                    ..BuildRequest::default()
                }),
                &control,
            )
            .unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::PathExcluded);
        assert_eq!(
            fs::read(root.join(&artifact.filename)).unwrap(),
            b"protected source"
        );
    }
    let limited = reopened.with_budget(SessionBudget {
        max_artifact_bytes: 1,
        ..SessionBudget::default()
    });
    let error = limited
        .execute(
            SessionRequest::Build(BuildRequest {
                action: BuildAction::Materialize,
                materialize: Some(MaterializeSpec {
                    output_dir: root.join("delivery"),
                    overwrite: false,
                }),
                artifact_ids: vec![ephemeral.artifacts[0].artifact_id.clone()],
                ..BuildRequest::default()
            }),
            &control,
        )
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(!root.join("delivery").exists());
}
