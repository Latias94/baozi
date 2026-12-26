use std::fs;
use std::io;
use std::path::PathBuf;

use serde_json::json;

use crate::{ExpectedHead, FaultPoint, FsStore, RevisionTarget, SessionErrorKind};

use super::*;

const ENTRY: &str = "bzi 1\nbody = box(10mm, 10mm, 10mm)\nnode { source: body }\n";
const USE_HELPER: &str =
    "bzi 1\nuse \"./helper.bzi\" as helper\nbody = helper.make()\nnode { source: body }\n";
const HELPER: &str =
    "bzi 1\noption up_axis = agnostic\npart make() -> shape { box(10mm, 10mm, 20mm) }\n";
const BROKEN: &str = "bzi 1\n@\n";

struct Workspace {
    _temp: tempfile::TempDir,
    entry: PathBuf,
    session: Session,
    control: SessionControl,
}

impl Workspace {
    fn new(source: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let entry = dir.join("entry.bzi");
        fs::write(&entry, source).unwrap();
        let control = SessionControl {
            asset_root: Some(dir.clone()),
            ..Default::default()
        };
        let session = Session::new(FsStore::init(dir.join("session")).unwrap());
        Self {
            _temp: temp,
            entry,
            session,
            control,
        }
    }

    fn call(&self, request: SessionRequest) -> SessionReceipt {
        self.session
            .execute_workspace(request, &self.entry, &self.control)
            .unwrap()
    }

    fn json(&self, request: serde_json::Value) -> SessionReceipt {
        self.call(serde_json::from_value(request).unwrap())
    }

    fn summary(&self) -> SessionReceipt {
        self.call(SessionRequest::Query(QueryKind::Summary {
            revision: Default::default(),
        }))
    }

    fn write(&self, path: &str, content: &str) -> Result<SessionReceipt, SessionError> {
        let request = EditRequest::new(
            format!("source-{path}"),
            ExpectedHead::ForceLatest,
            vec![EditOp::WriteModule {
                path: path.into(),
                content: content.into(),
            }],
        );
        self.session
            .execute_module_edit(request, &self.entry, &self.control)
    }
}

#[test]
fn entry_can_import_a_helper_created_while_the_workspace_is_broken() {
    let ws = Workspace::new(BROKEN);
    let unbound = ws.summary();
    assert!(unbound.rejected() && unbound.head.recipe_rev.is_none());
    let created = ws.write("./helper.bzi", HELPER).unwrap();
    assert!(created.committed && !created.rejected());
    assert!(created.head.recipe_rev.is_none());
    assert_eq!(
        fs::read_to_string(ws.entry.with_file_name("helper.bzi")).unwrap(),
        HELPER
    );
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), BROKEN);

    let recovered = ws.write("entry.bzi", USE_HELPER).unwrap();
    assert!(recovered.committed && !recovered.rejected());
    assert!(recovered.head.recipe_rev.is_some());
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), USE_HELPER);
    assert_eq!(ws.summary().head, recovered.head);
}

#[cfg(unix)]
#[test]
fn newly_written_modules_use_workspace_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let ws = Workspace::new(ENTRY);
    ws.summary();
    let reference = ws.entry.with_file_name("reference.bzi");
    fs::write(&reference, HELPER).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let expected = mode(&reference);
    let helper = ws.entry.with_file_name("helper.bzi");
    let created = ws.write("helper.bzi", HELPER).unwrap();
    assert!(created.committed);
    assert_eq!(mode(&helper), expected);
    let undone = ws.json(json!({
        "tool":"history", "action":"undo", "request_id":"undo-module-mode",
        "expected_head":created.head.expected(),
    }));
    assert!(undone.committed);
    assert!(!helper.exists());
    let redone = ws.json(json!({
        "tool":"history", "action":"redo", "request_id":"redo-module-mode",
        "expected_head":undone.head.expected(),
    }));
    assert!(redone.committed);
    assert_eq!(mode(&helper), expected);
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o640)).unwrap();
    let changed = ws.json(json!({
        "tool":"edit", "request_id":"update-mode", "expected_head":redone.head.expected(),
        "ops":[{"op":"write_module", "path":"helper.bzi", "content":HELPER.replace("20mm", "30mm")}]
    }));
    assert!(changed.committed);
    assert_eq!(mode(&helper), 0o640);
}

#[test]
fn external_repair_binds_modules_written_before_the_first_valid_recipe() {
    let ws = Workspace::new(BROKEN);
    let helper = ws.entry.with_file_name("helper.bzi");
    // The cold snapshot also preserves entry bytes that cannot be parsed as UTF-8.
    let broken = b"bzi 1\n# \xff\n";
    fs::write(&ws.entry, broken).unwrap();
    let created = ws.write("helper.bzi", HELPER).unwrap();
    assert!(created.committed && created.head.recipe_rev.is_none());
    fs::write(&ws.entry, ENTRY).unwrap();
    let repaired = ws.summary();
    assert_eq!(repaired.head.commit_seq, created.head.commit_seq + 1);
    assert!(repaired.head.recipe_rev.is_some());
    assert_eq!(ws.summary().head, repaired.head);

    let undo = ws.json(json!({
        "tool":"history", "action":"undo", "request_id":"undo-manual-repair",
        "expected_head":repaired.head.expected(),
    }));
    assert!(undo.committed && undo.head.recipe_rev.is_none());
    assert_eq!(fs::read(&ws.entry).unwrap(), broken);
    assert_eq!(fs::read_to_string(helper).unwrap(), HELPER);
    let observed = ws.summary();
    assert!(observed.rejected());
    assert_eq!(observed.head, undo.head);
    let redo = ws.json(json!({
        "tool":"history", "action":"redo", "request_id":"redo-manual-repair",
        "expected_head":undo.head.expected(),
    }));
    assert_eq!(redo.head.recipe_rev, repaired.head.recipe_rev);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
    assert_eq!(ws.summary().head, redo.head);
}

#[test]
fn summaries_detect_a_broken_entry_and_a_broken_import() {
    let ws = Workspace::new(USE_HELPER);
    let helper = ws.entry.with_file_name("helper.bzi");
    fs::write(&helper, HELPER).unwrap();
    let healthy = ws.summary();
    assert!(!healthy.rejected());
    for (file, valid) in [(&ws.entry, USE_HELPER), (&helper, HELPER)] {
        fs::write(file, BROKEN).unwrap();
        for action in ["status", "summary"] {
            let report =
                ws.call(serde_json::from_value(json!({"tool":"query", "action":action})).unwrap());
            assert!(report.rejected());
            assert_eq!(report.head, healthy.head);
            let diagnostic = &report.data["diagnostics"][0];
            assert_eq!(
                diagnostic["file"],
                file.file_name().unwrap().to_str().unwrap()
            );
            assert_eq!(diagnostic["line"], 2);
            assert_eq!(diagnostic["column"], 1);
            assert_eq!(report.code.as_deref(), Some("bzi.syntax_error"));
        }
        fs::write(file, valid).unwrap();
        assert_eq!(ws.summary().head, healthy.head);
    }
}

#[test]
fn history_navigation_replaces_broken_disk_bytes_with_the_target() {
    for rollback in [true, false] {
        let ws = Workspace::new(ENTRY);
        let first = ws.summary().head;
        let newer = ENTRY.replace("10mm", "20mm");
        fs::write(&ws.entry, &newer).unwrap();
        let second = ws.summary().head;
        assert_ne!(first.recipe_rev, second.recipe_rev);

        fs::write(&ws.entry, BROKEN).unwrap();
        let moved = ws.call(SessionRequest::History(if rollback {
            HistoryRequest::Rollback {
                request_id: "rollback".into(),
                expected_head: second.expected(),
                target: RevisionTarget::Commit(first.head_commit.unwrap()),
                message: None,
            }
        } else {
            HistoryRequest::Undo {
                request_id: "undo".into(),
                expected_head: second.expected(),
                message: None,
            }
        }));
        assert!(moved.committed);
        assert_eq!(moved.head.recipe_rev, first.recipe_rev);
        let (_, binding) = ws.session.disk_recipe_state(&ws.control).unwrap();
        // History now repairs the workspace itself, so status has nothing to resync.
        assert!(!binding.unwrap().fingerprint.is_empty());
        assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
        assert_eq!(ws.summary().head, moved.head);

        fs::write(&ws.entry, newer).unwrap();
        let synced = ws.summary();
        assert!(!synced.rejected());
        assert_eq!(synced.head.recipe_rev, second.recipe_rev);
        assert_eq!(synced.head.commit_seq, moved.head.commit_seq + 1);
        assert_eq!(ws.summary().head, synced.head);
    }
}

#[test]
fn module_batch_updates_a_part_signature_and_its_call_site_together() {
    let mut ws = Workspace::new(USE_HELPER);
    let helper = ws.entry.with_file_name("helper.bzi");
    fs::write(&helper, HELPER).unwrap();
    let before = ws.summary().head;
    let entry = USE_HELPER.replace("helper.make()", "helper.make(30mm)");
    let module = HELPER
        .replace("make()", "make(h: length)")
        .replace("20mm", "h");
    let edit = ws.call(
        serde_json::from_value(json!({
            "tool": "edit", "request_id": "change-signature", "expected_head": before.expected(),
            "ops": [
                {"op": "write_module", "path": "entry.bzi", "content": entry},
                {"op": "write_module", "path": "helper.bzi", "content": module},
            ]
        }))
        .unwrap(),
    );
    assert!(edit.committed, "{:?}", edit.gate_failures);
    assert_eq!(edit.head.commit_seq, before.commit_seq + 1);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), entry);
    assert_eq!(fs::read_to_string(&helper).unwrap(), module);
    assert_eq!(ws.summary().head, edit.head);

    ws.session.gc(&ws.control).unwrap();
    ws.session = Session::new(FsStore::open(ws.entry.with_file_name("session")).unwrap());
    // Undo reads committed source bytes even when an imported file disappeared.
    fs::remove_file(&helper).unwrap();
    fs::remove_file(&ws.entry).unwrap();
    let undo = ws.json(json!({
        "tool": "history", "action": "undo", "request_id": "undo-signature", "expected_head": edit.head.expected()
    }));
    assert_eq!(undo.head.recipe_rev, before.recipe_rev);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), USE_HELPER);
    assert_eq!(fs::read_to_string(&helper).unwrap(), HELPER);
    assert_eq!(ws.summary().head, undo.head);

    let redo = ws.json(json!({
        "tool": "history", "action": "redo", "request_id": "redo-signature", "expected_head": undo.head.expected()
    }));
    assert_eq!(redo.head.recipe_rev, edit.head.recipe_rev);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), entry);
    assert_eq!(fs::read_to_string(&helper).unwrap(), module);
    assert_eq!(ws.summary().head, redo.head);
}

#[test]
fn set_param_keeps_the_root_template_and_writes_the_effective_value() {
    let source = USE_HELPER.replace(
        "body = helper.make()",
        "param h: length = 10mm\nbody = helper.make(h)",
    );
    let module = HELPER
        .replace("make()", "make(h: length)")
        .replace("20mm", "h");
    let ws = Workspace::new(&source);
    let helper = ws.entry.with_file_name("helper.bzi");
    fs::write(&helper, &module).unwrap();
    let before = ws.summary();
    assert_eq!(before.data["template_attached"], true);
    let edit = ws.call(
        serde_json::from_value(json!({
            "tool": "edit", "request_id": "width", "expected_head": before.head.expected(),
            "ops": [{"op": "set_param", "name": "h", "value": 0.025}]
        }))
        .unwrap(),
    );
    assert!(edit.committed, "{:?}", edit.gate_failures);
    assert!(
        fs::read_to_string(&ws.entry)
            .unwrap()
            .contains("override h = 25mm")
    );
    assert_eq!(fs::read_to_string(&helper).unwrap(), module);
    assert_eq!(ws.summary().head, edit.head);
    let inspect = ws.json(json!({"tool":"query", "action":"inspect"}));
    let defs = inspect.data["recipe"]["defs"].as_object().unwrap();
    assert!(
        defs.values()
            .any(|def| def["size"] == json!([0.01, 0.01, 0.025]))
    );

    // Checkout and parameter previews use the pinned module sources after the workspace changes.
    let revision: crate::RecipeRevision =
        serde_json::from_value(inspect.data["revision"].clone()).unwrap();
    fs::remove_file(helper).unwrap();
    let preview = revision
        .preview_bzi_expansion(&Default::default(), ws.session.budget(), &ws.control)
        .unwrap();
    assert_eq!(preview.recipe().defs.len(), defs.len());
    let checked_out = revision
        .checkout_with_format(
            true,
            crate::CheckoutRecipeFormat::Bzi,
            &ws.session.budget().model,
            4096,
        )
        .unwrap();
    assert_eq!(checked_out, fs::read(&ws.entry).unwrap());
}

#[test]
fn malformed_batches_leave_every_source_and_head_untouched() {
    let ws = Workspace::new(USE_HELPER);
    let helper = ws.entry.with_file_name("helper.bzi");
    let new = ws.entry.with_file_name("new.bzi");
    fs::write(&helper, HELPER).unwrap();
    let head = ws.summary().head;
    for module in [
        BROKEN,
        "bzi 1\npart make() -> shape { box(false, 10mm, 20mm) }\n",
        "bzi 1\npart make() -> shape { box(0mm, 10mm, 20mm) }\n",
    ] {
        let rejected = ws.json(json!({
            "tool": "edit", "request_id": "invalid-batch", "expected_head": head.expected(),
            "ops": [
                {"op": "write_module", "path": "entry.bzi", "content": format!("{USE_HELPER}# edit\n")},
                {"op": "write_module", "path": "new.bzi", "content": HELPER},
                {"op": "write_module", "path": "helper.bzi", "content": module},
            ]
        }));
        assert!(rejected.rejected() && !rejected.committed);
        assert_eq!(rejected.head, head);
        assert_eq!(rejected.data["diagnostics"][0]["file"], "helper.bzi");
        assert_eq!(fs::read_to_string(&ws.entry).unwrap(), USE_HELPER);
        assert_eq!(fs::read_to_string(&helper).unwrap(), HELPER);
        assert!(!new.exists());
    }
}

#[test]
fn module_edit_preserves_pending_valid_disk_changes() {
    let ws = Workspace::new(USE_HELPER);
    let helper = ws.entry.with_file_name("helper.bzi");
    fs::write(&helper, HELPER).unwrap();
    let head = ws.summary().head;
    let external = HELPER.replace("20mm", "25mm");
    fs::write(&helper, &external).unwrap();
    let error = ws
        .write("helper.bzi", &HELPER.replace("20mm", "30mm"))
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::HeadConflict);
    assert_eq!(ws.session.head(&ws.control).unwrap(), head);
    assert_eq!(fs::read_to_string(helper).unwrap(), external);
    assert_eq!(ws.summary().head.commit_seq, head.commit_seq + 1);
}

#[test]
fn set_param_preserves_a_save_between_refresh_and_mutation() {
    let source = ENTRY.replace("body = box(10mm", "param w: length = 10mm\nbody = box(w");
    let ws = Workspace::new(&source);
    let head = ws.summary().head;
    let external = format!("{source}# saved after refresh\n");
    fs::write(&ws.entry, &external).unwrap();
    let request = serde_json::from_value(json!({
        "tool":"edit", "request_id":"width", "expected_head":head.expected(),
        "ops":[{"op":"set_param", "name":"w", "value":0.025}],
    }))
    .unwrap();
    let error = ws
        .session
        .mutate(request, None, &ws.control, false, Some(&ws.entry))
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::HeadConflict);
    assert_eq!(ws.session.head(&ws.control).unwrap(), head);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), external);
}

#[test]
fn duplicate_module_destinations_are_rejected_before_any_write() {
    let ws = Workspace::new(ENTRY);
    let head = ws.summary().head;
    let duplicate = EditRequest::new(
        "duplicate-module",
        head.expected(),
        ["helper.bzi", "./helper.bzi"]
            .map(|path| EditOp::WriteModule {
                path: path.into(),
                content: HELPER.into(),
            })
            .into(),
    );
    let error = ws
        .session
        .execute_module_edit(duplicate, &ws.entry, &ws.control)
        .unwrap_err();
    assert_eq!(error.code(), "invalid_request");
    assert!(error.message.contains("duplicate"));
    assert!(!ws.entry.with_file_name("helper.bzi").exists());
    assert_eq!(ws.summary().head, head);
}

#[test]
fn undo_to_genesis_and_redo_do_not_trigger_external_sync() {
    let ws = Workspace::new(ENTRY);
    let first = ws.summary().head;
    let undo = ws.json(json!({
        "tool": "history", "action": "undo", "request_id": "undo-first", "expected_head": first.expected(),
    }));
    assert!(undo.committed && undo.head.recipe_rev.is_none());
    assert_eq!(ws.summary().head, undo.head);
    let redo = ws.json(json!({
        "tool": "history", "action": "redo", "request_id": "redo-first", "expected_head": undo.head.expected(),
    }));
    assert!(redo.committed);
    assert_eq!(redo.head.recipe_rev, first.recipe_rev);
    assert_eq!(ws.summary().head, redo.head);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
}

#[test]
fn workspace_history_can_restore_a_legacy_single_file_commit() {
    let ws = Workspace::new(ENTRY);
    let first = ws
        .session
        .execute_json(
            &json!({
                "tool":"edit", "request_id":"legacy", "expected_head":"force_latest",
                "ops":[{"op":"replace_recipe", "recipe":ENTRY}]
            })
            .to_string(),
            &ws.control,
        )
        .unwrap();
    assert!(first.committed);
    fs::write(&ws.entry, ENTRY.replace("10mm", "20mm")).unwrap();
    let synced = ws.summary();
    assert_ne!(synced.head.recipe_rev, first.head.recipe_rev);
    let restored = ws.json(json!({
        "tool":"history", "action":"rollback", "request_id":"legacy-rollback", "expected_head":synced.head.expected(),
        "target": {"commit":first.head.head_commit}
    }));
    assert_eq!(restored.head.recipe_rev, first.head.recipe_rev);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
    assert_eq!(ws.summary().head, restored.head);
}

#[test]
fn rollback_restores_a_full_tree_and_removes_only_session_created_modules() {
    let ws = Workspace::new(USE_HELPER);
    let helper = ws.entry.with_file_name("helper.bzi");
    let unused = ws.entry.with_file_name("unused.bzi");
    let created = ws.entry.with_file_name("created.bzi");
    let user = ws.entry.with_file_name("user.bzi");
    fs::write(&helper, HELPER).unwrap();
    fs::write(&unused, "bzi 1\n# existing unused module\n").unwrap();
    let first = ws.summary().head;
    let edit = ws.json(json!({
        "tool": "edit", "request_id": "create-module", "expected_head": first.expected(),
        "ops": [
            {"op": "write_module", "path": "entry.bzi", "content": format!("{USE_HELPER}# edited\n")},
            {"op": "write_module", "path": "helper.bzi", "content": HELPER.replace("20mm", "40mm")},
            {"op": "write_module", "path": "unused.bzi", "content": HELPER},
            {"op": "write_module", "path": "created.bzi", "content": HELPER},
        ]
    }));
    assert!(edit.committed && created.is_file());
    assert_eq!(ws.summary().head, edit.head);
    fs::write(&user, HELPER).unwrap();
    let rolled_back = ws.json(json!({
        "tool": "history", "action": "rollback", "request_id": "restore-initial", "expected_head": edit.head.expected(),
        "target": {"commit": first.head_commit},
    }));
    assert_eq!(rolled_back.head.recipe_rev, first.recipe_rev);
    assert!(!created.exists());
    assert_eq!(fs::read_to_string(user).unwrap(), HELPER);
    assert_eq!(
        fs::read_to_string(unused).unwrap(),
        "bzi 1\n# existing unused module\n"
    );
    assert_eq!(fs::read_to_string(helper).unwrap(), HELPER);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), USE_HELPER);
    assert_eq!(ws.summary().head, rolled_back.head);
}

#[test]
fn redo_rejects_an_untracked_replacement_and_restores_a_tracked_deletion() {
    let ws = Workspace::new(ENTRY);
    let helper = ws.entry.with_file_name("helper.bzi");
    ws.summary();
    let written = ws.write("helper.bzi", HELPER).unwrap();
    let undo = ws.json(json!({
        "tool":"history", "action":"undo", "request_id":"undo-create",
        "expected_head":written.head.expected(),
    }));
    assert!(!helper.exists());

    let redo = json!({
        "tool":"history", "action":"redo", "request_id":"redo-create",
        "expected_head":undo.head.expected(),
    });
    let external = "bzi 1\n# user file\n";
    fs::write(&helper, external).unwrap();
    let error = ws
        .session
        .execute_workspace(
            serde_json::from_value(redo.clone()).unwrap(),
            &ws.entry,
            &ws.control,
        )
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::HeadConflict);
    assert_eq!(fs::read_to_string(&helper).unwrap(), external);
    assert_eq!(ws.session.head(&ws.control).unwrap(), undo.head);
    fs::remove_file(&helper).unwrap();
    let recreated = ws.json(redo);
    assert!(recreated.committed);
    assert_eq!(fs::read_to_string(&helper).unwrap(), HELPER);

    fs::remove_file(&helper).unwrap();
    let synced = ws.summary();
    assert_eq!(synced.head.commit_seq, recreated.head.commit_seq + 1);
    let undo = ws.json(json!({
        "tool":"history", "action":"undo", "request_id":"undo-deletion",
        "expected_head":synced.head.expected(),
    }));
    assert_eq!(fs::read_to_string(&helper).unwrap(), HELPER);
    let redo = ws.json(json!({
        "tool":"history", "action":"redo", "request_id":"redo-deletion",
        "expected_head":undo.head.expected(),
    }));
    assert!(redo.committed);
    assert!(!helper.exists());
    assert_eq!(ws.summary().head, redo.head);
}

#[test]
fn replace_recipe_writes_through_and_reports_why_a_json_edit_detached_the_template() {
    let ws = Workspace::new(ENTRY);
    let helper = ws.entry.with_file_name("helper.bzi");
    fs::write(&helper, HELPER).unwrap();
    let before = ws.summary().head;
    fs::write(&ws.entry, BROKEN).unwrap();
    let replaced = ws.json(json!({
        "tool":"edit", "request_id":"replace", "expected_head":before.expected(),
        "ops":[{"op":"replace_recipe", "recipe":USE_HELPER}]
    }));
    assert!(replaced.committed);
    assert_eq!(fs::read_to_string(&ws.entry).unwrap(), USE_HELPER);
    assert_eq!(ws.summary().head, replaced.head);
    let renamed = ws.json(json!({
        "tool":"edit", "request_id":"raw-edit", "expected_head":replaced.head.expected(),
        "ops":[{"op":"set_name", "name":"detached"}]
    }));
    let summary = ws.summary();
    assert_eq!(summary.head, renamed.head);
    assert_eq!(summary.data["template_attached"], false);
    assert_eq!(summary.data["template_detach_reason"], "structural_edit");
    let projected =
        DiskRecipeSnapshot::load(&ws.entry, &[], ws.session.budget(), &ws.control).unwrap();
    let (_, binding) = ws.session.disk_recipe_state(&ws.control).unwrap();
    assert_eq!(binding.unwrap().fingerprint, projected.binding.fingerprint);

    let error = ws.session.execute_workspace(serde_json::from_value(json!({
        "tool":"edit", "request_id":"detached-param", "expected_head":renamed.head.expected(),
        "ops":[{"op":"set_param", "name":"width", "value":1.0}]
    })).unwrap(), &ws.entry, &ws.control).unwrap_err();
    assert_eq!(error.code(), "template_detached");
    assert!(error.message.contains("replace_recipe"));
}

#[cfg(unix)]
#[test]
fn module_paths_stay_inside_the_entry_directory() {
    use std::os::unix::fs::symlink;

    let ws = Workspace::new(ENTRY);
    let outside = tempfile::tempdir().unwrap();
    let external_file = outside.path().join("outside.bzi");
    fs::write(&external_file, HELPER).unwrap();
    symlink(&external_file, ws.entry.with_file_name("symlink.bzi")).unwrap();
    symlink(outside.path(), ws.entry.with_file_name("symlink")).unwrap();
    for path in [
        "../escape.bzi",
        "inside/../escape.bzi",
        "file.txt",
        "symlink.bzi",
        "symlink/new.bzi",
    ] {
        let error = ws.write(path, HELPER).unwrap_err();
        assert_eq!(
            error.kind,
            SessionErrorKind::PathExcluded,
            "{path}: {error}"
        );
    }
    assert!(!outside.path().join("new.bzi").exists());
    assert_eq!(fs::read_to_string(external_file).unwrap(), HELPER);
    let invalid = ws.write("unused.bzi", BROKEN).unwrap();
    assert!(invalid.rejected());
    assert_eq!(invalid.data["diagnostics"][0]["file"], "unused.bzi");
    assert!(!ws.entry.with_file_name("unused.bzi").exists());

    let nested = ws.entry.with_file_name("nested");
    fs::create_dir(&nested).unwrap();
    let invalid = ws.write("nested/unused.bzi", BROKEN).unwrap();
    assert_eq!(invalid.data["diagnostics"][0]["file"], "nested/unused.bzi");
    assert!(!nested.join("unused.bzi").exists());
    assert!(ws.write("nested/unused.bzi", HELPER).unwrap().committed);
    assert_eq!(
        fs::read_to_string(nested.join("unused.bzi")).unwrap(),
        HELPER
    );
}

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
