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
    let path = directory.path().canonicalize().unwrap();
    let control = SessionControl::default();
    let session = Session::new(FsStore::init(&path).unwrap());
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
    let session = Session::new(FsStore::open(&path).unwrap());
    let failure = session
        .execute(
            SessionRequest::History(HistoryRequest::Rollback {
                request_id: "old-id".into(),
                expected_head: ExpectedHead::ForceLatest,
                target: RevisionTarget::Commit(first.head.head_commit.unwrap()),
                message: None,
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
    let read_only = Session::new(FsStore::open_read_only(&path).unwrap());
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
    let mut control = SessionControl::default();
    control.export_root = Some(root);
    let mut request = match edit("generate", ExpectedHead::ForceLatest, "model") {
        SessionRequest::Edit(request) => request,
        _ => unreachable!(),
    };
    request.outputs.checkout_recipe = Some(CheckoutRecipeSpec {
        filename: "model.bzi".into(),
        template: false,
        asset_lock_filename: None,
        format: Default::default(),
    });
    let spec = MaterializeSpec {
        output_dir: destination,
        overwrite: true,
        target_filenames: Default::default(),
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
                SessionRequest::Build({
                    let mut build_request = BuildRequest::default();
                    build_request.action = BuildAction::Materialize;
                    build_request.materialize = Some(spec.clone());
                    build_request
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
fn superseded_automatic_delivery_conflicts_even_when_newer_output_already_matches() {
    use std::sync::mpsc;
    use std::time::Duration;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let store = FsStore::init(root.join("session")).unwrap();
    let session = Session::new(store.clone());
    let mut control = SessionControl::default();
    control.export_root = Some(root.clone());
    let spec = MaterializeSpec {
        output_dir: root.join("output"),
        overwrite: true,
        target_filenames: Default::default(),
    };
    let submit = |session: &Session, id: &str, name: &str| {
        let SessionRequest::Edit(mut request) = edit(id, ExpectedHead::ForceLatest, name) else {
            unreachable!()
        };
        request.outputs.checkout_recipe = Some(CheckoutRecipeSpec {
            filename: "model.bzi".into(),
            template: false,
            asset_lock_filename: None,
            format: Default::default(),
        });
        request.materialize = Some(spec.clone());
        session
            .execute(SessionRequest::Edit(request), &control)
            .unwrap()
    };
    let initial = submit(&session, "initial", "newer");
    assert!(initial.committed);
    assert_eq!(
        initial.materialization.unwrap().status,
        MaterializationStatus::Complete
    );
    let target = spec.output_dir.join("model.bzi");
    let newer_bytes = fs::read(&target).unwrap();

    let (published, commits) = mpsc::channel();
    let writer = Session::new(store.clone().with_fault_injector(move |point| {
        if point == FaultPoint::AfterHeadCommitBeforeReturn {
            published.send(()).unwrap();
        }
        Ok(())
    }));
    let (older, newer) = std::thread::scope(|scope| {
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(store.root().join("MATERIALIZE.lock"))
            .unwrap();
        lock.lock().unwrap();
        let older = scope.spawn(|| submit(&writer, "older", "older"));
        commits.recv_timeout(Duration::from_secs(5)).unwrap();
        let newer = scope.spawn(|| submit(&writer, "newer", "newer"));
        commits.recv_timeout(Duration::from_secs(5)).unwrap();
        // Both commits are visible before either delivery can acquire its publication lock.
        drop(lock);
        (older.join().unwrap(), newer.join().unwrap())
    });
    assert!(older.committed && newer.committed);
    assert_eq!(older.head.commit_seq + 1, newer.head.commit_seq);
    let failed = older.materialization.unwrap();
    assert_eq!(failed.status, MaterializationStatus::Failed);
    assert_eq!(
        failed.error.unwrap().kind,
        SessionErrorKind::MaterializationConflict
    );
    let complete = newer.materialization.unwrap();
    assert_eq!(complete.status, MaterializationStatus::Complete);
    assert_eq!(
        complete.files[0].status,
        MaterializedFileOutcome::AlreadyMatched
    );
    assert_eq!(fs::read(&target).unwrap(), newer_bytes);

    let historical = session
        .execute(
            SessionRequest::Build({
                let mut build_request = BuildRequest::default();
                build_request.action = BuildAction::Materialize;
                build_request.artifact_ids = vec![older.artifacts[0].artifact_id.clone()];
                build_request.materialize = Some(spec);
                build_request
            }),
            &control,
        )
        .unwrap();
    assert_eq!(
        historical.materialization.unwrap().status,
        MaterializationStatus::Complete
    );
    let recipe: serde_json::Value = serde_json::from_slice(&fs::read(target).unwrap()).unwrap();
    assert_eq!(recipe["name"], "older");
}

#[test]
fn session_directory_is_excluded_even_with_overwrite_when_staging_an_edit() {
    let directory = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(directory.path()).unwrap();
    let internal = root.join("session");
    let session = Session::new(FsStore::init(&internal).unwrap());
    let mut control = SessionControl::default();
    control.export_root = Some(root);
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
                nested_format_ids: Vec::new(),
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
    for path in ["model.bzi", "lock.json", "recipe-input.json"] {
        fs::write(root.join(path), b"protected source").unwrap();
    }
    let mut control = SessionControl::default();
    control.asset_root = Some(root.clone());
    control.export_root = Some(root.clone());
    control.input_paths = vec![root.join("recipe-input.json")];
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
    let mut export_only = SessionControl::default();
    export_only.export_root = Some(root.clone());
    let mut changed_grant = export_only.clone();
    changed_grant.asset_root = Some(root.join("different"));
    for artifact in [&committed.artifacts[0], &ephemeral.artifacts[0]] {
        for delivery_control in [&export_only, &changed_grant] {
            let error = reopened
                .execute(
                    SessionRequest::Build({
                        let mut build_request = BuildRequest::default();
                        build_request.action = BuildAction::Materialize;
                        build_request.materialize = Some(MaterializeSpec {
                            output_dir: root.clone(),
                            overwrite: true,
                            target_filenames: Default::default(),
                        });
                        build_request.artifact_ids = vec![artifact.artifact_id.clone()];
                        build_request
                    }),
                    delivery_control,
                )
                .unwrap_err();
            assert_eq!(error.kind, SessionErrorKind::PathExcluded);
            assert_eq!(
                fs::read(root.join(&artifact.filename)).unwrap(),
                b"protected source"
            );
        }
        let renamed = reopened
            .execute(
                SessionRequest::Build({
                    let mut build_request = BuildRequest::default();
                    build_request.action = BuildAction::Materialize;
                    build_request.materialize = Some(MaterializeSpec {
                        output_dir: root.clone(),
                        overwrite: true,
                        target_filenames: [(artifact.filename.clone(), "recipe-input.json".into())]
                            .into(),
                    });
                    build_request.artifact_ids = vec![artifact.artifact_id.clone()];
                    build_request
                }),
                &export_only,
            )
            .unwrap_err();
        assert_eq!(renamed.kind, SessionErrorKind::PathExcluded);
    }
    #[cfg(unix)]
    {
        // A source renamed to a previously unrelated output keeps its captured file identity.
        fs::rename(root.join("model.bzi"), root.join("moved.bin")).unwrap();
        let renamed = reopened
            .execute(
                SessionRequest::Build({
                    let mut build_request = BuildRequest::default();
                    build_request.action = BuildAction::Materialize;
                    build_request.artifact_ids = vec![committed.artifacts[0].artifact_id.clone()];
                    build_request.materialize = Some(MaterializeSpec {
                        output_dir: root.clone(),
                        overwrite: true,
                        target_filenames: [("model.bzi".into(), "moved.bin".into())].into(),
                    });
                    build_request
                }),
                &export_only,
            )
            .unwrap_err();
        assert_eq!(renamed.kind, SessionErrorKind::PathExcluded);
        assert_eq!(
            fs::read(root.join("moved.bin")).unwrap(),
            b"protected source"
        );
    }

    let error = reopened
        .materialize_generated(
            &[RevisionTarget::Commit(
                committed.head.head_commit.clone().unwrap(),
            )],
            &MaterializeSpec {
                output_dir: root.clone(),
                overwrite: true,
                target_filenames: Default::default(),
            },
            &[(
                "recipe-input.json".into(),
                baozi_core::SharedBytes::from(&b"heatmap"[..]),
            )],
            &export_only,
        )
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::PathExcluded);

    let report = reopened
        .execute(
            SessionRequest::Build({
                let mut build_request = BuildRequest::default();
                build_request.action = BuildAction::Materialize;
                build_request.artifact_ids = vec![committed.artifacts[0].artifact_id.clone()];
                build_request.materialize = Some(MaterializeSpec {
                    output_dir: root.join("renamed"),
                    overwrite: false,
                    target_filenames: [("model.bzi".into(), "new.bzi".into())].into(),
                });
                build_request
            }),
            &export_only,
        )
        .unwrap()
        .materialization
        .unwrap();
    assert_eq!(report.status, MaterializationStatus::Complete);
    assert_eq!(report.files[0].filename, "new.bzi");
    assert!(
        fs::read(root.join("renamed/new.bzi"))
            .unwrap()
            .starts_with(b"{")
    );
    let limited = reopened.with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.max_artifact_bytes = 1;
        session_budget
    });
    let error = limited
        .execute(
            SessionRequest::Build({
                let mut build_request = BuildRequest::default();
                build_request.action = BuildAction::Materialize;
                build_request.materialize = Some(MaterializeSpec {
                    output_dir: root.join("delivery"),
                    overwrite: false,
                    target_filenames: Default::default(),
                });
                build_request.artifact_ids = vec![ephemeral.artifacts[0].artifact_id.clone()];
                build_request
            }),
            &control,
        )
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(!root.join("delivery").exists());
}

#[test]
fn read_only_dry_run_checks_real_destinations_and_never_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let session_dir = root.join("session");
    let store = FsStore::init(&session_dir).unwrap();
    let baseline = apply(&Session::new(store), "initial", "box").head;
    let input = root.join("recipe-input.bzi");
    fs::write(&input, b"source").unwrap();
    let session = Session::new(FsStore::open_read_only(&session_dir).unwrap());
    let mut control = SessionControl::default();
    control.read_only = true;
    control.export_root = Some(root.clone());
    control.input_paths = vec![input.clone()];
    fn snapshot(
        root: &std::path::Path,
        dir: &std::path::Path,
    ) -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                entries.extend(snapshot(root, &entry.path()));
            } else {
                entries.push((
                    entry.path().strip_prefix(root).unwrap().to_owned(),
                    fs::read(entry.path()).unwrap(),
                ));
            }
        }
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        entries
    }
    let before = snapshot(&root, &root);
    let mut request = json!({
        "tool": "edit", "request_id": "planned", "expected_head": baseline.expected(),
        "ops": [{"op": "set_name", "name": "changed"}],
        "outputs": {"checkout_recipe": {"filename": "recipe-input.bzi"}},
        "materialize": {"output_dir": root, "overwrite": true}
    });
    let execute = |request: &serde_json::Value| {
        session.dry_run_execute(
            serde_json::from_str(&request.to_string()).unwrap(),
            &control,
        )
    };
    assert_eq!(
        execute(&request).unwrap_err().kind,
        SessionErrorKind::PathExcluded
    );
    request["materialize"]["output_dir"] = json!(session_dir);
    assert_eq!(
        execute(&request).unwrap_err().kind,
        SessionErrorKind::PathExcluded
    );
    request["materialize"]["output_dir"] = json!(root.join("new-output"));
    let planned = execute(&request).unwrap();
    assert!(!planned.committed && !planned.rejected());
    assert_eq!(planned.artifacts.len(), 1);
    assert_eq!(planned.head, baseline);
    assert_eq!(snapshot(&root, &root), before);
}
