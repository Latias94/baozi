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
fn history_navigation_while_broken_resyncs_unchanged_restored_bytes() {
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
        assert!(binding.unwrap().fingerprint.is_empty());
        assert!(ws.summary().rejected());

        fs::write(&ws.entry, newer).unwrap();
        let synced = ws.summary();
        assert!(!synced.rejected());
        assert_eq!(synced.head.recipe_rev, second.recipe_rev);
        assert_eq!(synced.head.commit_seq, moved.head.commit_seq + 1);
        assert_eq!(ws.summary().head, synced.head);
    }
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
    for (path, content) in [("entry.bzi", newer.as_str()), ("helper.bzi", HELPER)] {
        assert_eq!(
            ws.write(path, content).unwrap_err().kind,
            SessionErrorKind::Io
        );
        assert_eq!(ws.session.head(&ws.control).unwrap(), baseline);
        assert_eq!(fs::read_to_string(&ws.entry).unwrap(), ENTRY);
        assert!(!ws.entry.with_file_name("helper.bzi").exists());
    }
}
