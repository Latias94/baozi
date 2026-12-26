use super::*;

#[test]
fn head_publication_failure_restores_existing_source_and_removes_new_source() {
    let mut ws = Workspace::new(ENTRY);
    let baseline = ws.summary().head;
    let store = ws.entry.with_file_name("session");
    ws.session = Session::new(FsStore::open(store).unwrap().with_fault_injector(|stage| {
        if stage == FaultPoint::AfterHeadSyncBeforeRename {
            return Err(io::Error::other("head publication interrupted"));
        }
        Ok(())
    }));
    let newer = ENTRY.replace("10mm", "20mm");
    let batch = EditRequest::new(
        "broken-publish",
        baseline.expected(),
        vec![
            EditOp::WriteModule {
                path: "entry.bzi".into(),
                content: newer,
            },
            EditOp::WriteModule {
                path: "helper.bzi".into(),
                content: HELPER.into(),
            },
        ],
    );
    assert_eq!(
        ws.session
            .execute_module_edit(batch, &ws.entry, &ws.control)
            .unwrap_err()
            .kind,
        SessionErrorKind::Io
    );
    assert_eq!(ws.session.head(&ws.control).unwrap(), baseline);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
    assert!(!ws.entry.with_file_name("helper.bzi").exists());
}

#[test]
fn history_protects_external_saves_in_entries_and_modules() {
    for action in ["undo", "redo", "rollback"] {
        for name in ["entry.bzi", "helper.bzi", "unused.bzi"] {
            let ws = Workspace::new(USE_HELPER);
            fs::write(ws.entry.with_file_name("helper.bzi"), HELPER).unwrap();
            ws.summary();
            let first = ws.write("unused.bzi", HELPER).unwrap();
            let changed = ws
                .write("entry.bzi", &format!("{USE_HELPER}# edited\n"))
                .unwrap();
            let head = if action == "redo" {
                ws.json(json!({"tool":"history","action":"undo","request_id":"prepare","expected_head":changed.head.expected()})).head
            } else {
                changed.head
            };
            let path = ws.entry.with_file_name(name);
            let saved = format!("{}# external save\n", fs::read_to_string(&path).unwrap());
            fs::write(&path, &saved).unwrap();
            let mut request = json!({"tool":"history","action":action,"request_id":"move","expected_head":head.expected()});
            if action == "rollback" {
                request["target"] = json!({"commit":first.head.head_commit});
            }
            let error = ws
                .session
                .execute_workspace(
                    serde_json::from_value(request).unwrap(),
                    &ws.entry,
                    &ws.control,
                )
                .unwrap_err();
            assert_eq!(
                error.kind,
                SessionErrorKind::HeadConflict,
                "{name} {action}"
            );
            assert_eq!(fs::read_to_string(path).unwrap(), saved);
            assert_eq!(ws.session.head(&ws.control).unwrap(), head);
        }
    }
}

#[test]
fn workspace_retry_does_not_sync_later_saves() {
    let ws = Workspace::new(
        &ENTRY
            .replace("body =", "param h: length = 10mm\nbody =")
            .replace("box(10mm", "box(h"),
    );
    let request = json!({"tool":"edit","request_id":"set","expected_head":ws.summary().head.expected(),"ops":[{"op":"set_param","name":"h","value":0.03}]});
    let committed = ws.json(request.clone());
    assert!(committed.committed);
    for source in [ENTRY, BROKEN] {
        fs::write(&ws.entry, source).unwrap();
        let retry = ws.json(request.clone());
        assert!(retry.replayed);
        assert_eq!(retry.head, committed.head);
        assert_eq!(ws.session.head(&ws.control).unwrap(), committed.head);
        assert_eq!(fs::read_to_string(&ws.entry).unwrap(), source);
    }
}

#[test]
fn replay_checks_original_binding_even_after_another_commit() {
    let ws = Workspace::new(ENTRY);
    let other = ws.entry.with_file_name("second.bzi");
    fs::write(&other, ENTRY).unwrap();
    let snapshot =
        DiskRecipeSnapshot::load(&ws.entry, &[], ws.session.budget(), &ws.control).unwrap();
    let apply = |id: &str, entry: Option<&Path>| {
        let binding = entry.map(|path| {
            DiskRecipeSnapshot::load(path, &[], ws.session.budget(), &ws.control)
                .unwrap()
                .binding
        });
        ws.session.execute_edit_with_baseline_plan(
            EditRequest::new(id, ExpectedHead::ForceLatest, vec![]),
            &ws.control,
            false,
            |_| {
                Ok(
                    BaselineEditPlan::new(vec![snapshot.replacement.clone()], None)
                        .with_disk_recipe(binding.clone()),
                )
            },
        )
    };
    assert!(apply("first", Some(&ws.entry)).unwrap().committed);
    assert!(apply("detach", None).unwrap().committed);
    assert!(apply("first", Some(&ws.entry)).unwrap().replayed);
    for result in [
        apply("first", Some(&other)),
        apply("first", None),
        apply("detach", Some(&ws.entry)),
    ] {
        assert_eq!(
            result.unwrap_err().kind,
            SessionErrorKind::IdempotencyConflict
        );
    }
}

#[test]
fn failed_rollback_preserves_backup_and_prevents_mixed_sync() {
    let mut ws = Workspace::new(ENTRY);
    let baseline = ws.summary().head;
    let root = ws.entry.with_file_name("session");
    let path = ws.entry.clone();
    let saved = ENTRY.replace("10mm", "30mm");
    let external = saved.clone();
    ws.session = Session::new(
        FsStore::open(&root)
            .unwrap()
            .with_fault_injector(move |stage| {
                if stage == FaultPoint::AfterHeadSyncBeforeRename {
                    fs::write(&path, &external)?;
                    return Err(io::Error::other("intervening writer"));
                }
                Ok(())
            }),
    );
    let installed = ENTRY.replace("10mm", "20mm");
    let error = ws.write("entry.bzi", &installed).unwrap_err();
    let backup = Path::new(error.message.split_once("backup retained at ").unwrap().1);
    assert_eq!(fs::read_to_string(backup).unwrap(), ENTRY);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), saved);
    assert!(FsStore::open_read_only(&root).is_err());
    assert!(
        ws.session
            .refresh_disk_recipe(&ws.entry, &ws.control)
            .is_err()
    );
    assert_eq!(ws.session.head(&ws.control).unwrap(), baseline);
    assert!(backup.exists());
    fs::write(&ws.entry, &installed).unwrap();
    ws.session.recover(false, &ws.control).unwrap();
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
    assert!(!backup.exists());
    assert!(!root.join("PUBLISH.json").exists());
}

#[test]
fn unfinished_batch_recovers_in_the_direction_of_visible_head() {
    for forward in [false, true] {
        let mut ws = Workspace::new(ENTRY);
        let baseline = ws.summary().head;
        let root = ws.entry.with_file_name("session");
        ws.session = Session::new(FsStore::open(&root).unwrap().with_fault_injector(
            move |stage| {
                if !forward && stage == FaultPoint::AfterHeadSyncBeforeRename {
                    panic!("simulate crash");
                }
                if forward && stage == FaultPoint::AfterHeadRenameBeforeDirSync {
                    return Err(io::Error::other("sync failed"));
                }
                Ok(())
            },
        ));
        let helper = ws.entry.with_file_name("helper.bzi");
        let batch = json!({"tool":"edit","request_id":"batch","expected_head":baseline.expected(),"ops":[{"op":"write_module","path":"entry.bzi","content":USE_HELPER},{"op":"write_module","path":"helper.bzi","content":HELPER}]});
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ws.json(batch)));
        if forward {
            assert!(result.unwrap().durability_warning.is_some());
        } else {
            assert!(result.is_err());
        }
        assert!(root.join("PUBLISH.json").exists());
        // Simulate one durable module installation and one still at the old state.
        fs::remove_file(&helper).unwrap();
        if forward {
            assert!(
                ws.session
                    .refresh_disk_recipe(&ws.entry, &ws.control)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(fs::read_to_string(&helper).unwrap(), HELPER);
        } else {
            ws.session = Session::new(FsStore::open(&root).unwrap());
            assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
            assert!(!helper.exists());
        }
        assert_eq!(
            ws.summary().head.commit_seq,
            baseline.commit_seq + u64::from(forward)
        );
        assert!(!root.join("PUBLISH.json").exists());
    }
}

#[test]
fn history_protects_unsaved_entry_after_non_workspace_commit() {
    let ws = Workspace::new(ENTRY);
    let synced = ws.summary().head;
    // Commit a non-workspace structural edit directly via Session::execute so the latest
    // CommitRecord has `workspace: None` while HEAD still carries the disk binding.
    let renamed = ws
        .session
        .execute(
            SessionRequest::Edit(EditRequest::new(
                "rename-only",
                synced.expected(),
                vec![EditOp::SetName {
                    name: Some("renamed".into()),
                }],
            )),
            &ws.control,
        )
        .unwrap();
    assert!(renamed.committed);

    let external = ENTRY.replace("10mm", "25mm");
    fs::write(&ws.entry, &external).unwrap();
    let error = ws
        .session
        .execute_workspace(
            serde_json::from_value(json!({
                "tool": "history",
                "action": "undo",
                "request_id": "undo-after-rename",
                "expected_head": renamed.head.expected(),
            }))
            .unwrap(),
            &ws.entry,
            &ws.control,
        )
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::HeadConflict);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), external);
    assert_eq!(ws.session.head(&ws.control).unwrap(), renamed.head);
}

#[test]
fn broken_sibling_does_not_mask_valid_entry_edits_on_history_move() {
    let ws = Workspace::new(USE_HELPER);
    let helper = ws.entry.with_file_name("helper.bzi");
    fs::write(&helper, HELPER).unwrap();
    ws.summary();
    let changed = ws
        .write("entry.bzi", &format!("{USE_HELPER}# committed\n"))
        .unwrap();

    // User makes a valid edit in entry.bzi while helper.bzi is corrupted or deleted.
    let valid_entry_edit = format!("{USE_HELPER}# user unsaved edit\n");
    fs::write(&ws.entry, &valid_entry_edit).unwrap();
    fs::write(&helper, BROKEN).unwrap();

    let error = ws
        .session
        .execute_workspace(
            serde_json::from_value(json!({
                "tool": "history",
                "action": "undo",
                "request_id": "undo-with-broken-helper",
                "expected_head": changed.head.expected(),
            }))
            .unwrap(),
            &ws.entry,
            &ws.control,
        )
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::HeadConflict);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), valid_entry_edit);
    assert_eq!(ws.session.head(&ws.control).unwrap(), changed.head);
}
