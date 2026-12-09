//! Checks that disk observation and the primer registry survive source edits.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::collections::BTreeSet;

use baozi_model::recipe::metadata;
use baozi_session::{MemoryStore, Session, SessionControl, registry};
use serde_json::json;

#[test]
fn describe_index_and_model_metadata_are_bijective() {
    let description = registry::describe(None).unwrap();
    let ops = description["node_ops"].as_array().unwrap();
    let described: BTreeSet<_> = ops
        .iter()
        .map(|operation| operation["name"].as_str().unwrap())
        .collect();
    let metadata = metadata::node_ops();
    let modeled: BTreeSet<_> = metadata.iter().map(|operation| operation.name).collect();
    assert_eq!(modeled.len(), metadata.len(), "duplicate model descriptor");
    assert_eq!(described.len(), ops.len(), "duplicate registry description");
    assert_eq!(described, modeled);
    for op in [
        "loft",
        "subdivide",
        "deform",
        "collision_proxy",
        "project_decal",
    ] {
        assert!(described.contains(op), "missing {op}");
    }
    assert_eq!(
        description["topics"],
        json!([
            "primer",
            "formats",
            "std",
            "std/fasteners",
            "std/humanoid",
            "std/profiles"
        ])
    );
}

#[test]
fn describe_primer_uses_the_same_text_without_a_recipe() {
    let session = Session::new(MemoryStore::default());
    let receipt = session
        .execute_json(
            r#"{"tool":"query","action":"describe","op":"primer"}"#,
            &SessionControl::default(),
        )
        .unwrap();
    assert_eq!(receipt.head.commit_seq, 0);
    assert_eq!(receipt.data, registry::describe(Some("primer")).unwrap());
    let primer = receipt.data["primer"].as_str().unwrap();
    assert!(!primer.trim().is_empty() && primer.len() < 7_200);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod disk {
    use std::fs;
    use std::path::Path;

    use baozi_session::{
        BaselineEditPlan, ChangedParts, DiskRecipeBinding, DiskRecipeObservation,
        DiskRecipeSnapshot, EditOp, EditRequest, FsStore, HistoryRequest, QueryKind,
        RevisionTarget, SessionBudget, SessionHead, SessionReceipt, SessionRequest,
    };

    use super::*;

    const MAIN: &str =
        "bzi 1\nuse \"./stage.bzi\" as stage\nbody = stage.make()\nnode { source: body }\n";
    const FIRST_STAGE: &str = "bzi 1\npart make() -> shape { box(15mm, 20mm, 10mm) }\n";
    const REPAIRED_STAGE: &str = "bzi 1\npart make() -> shape { box(15mm, 20mm, 16mm) }\n";
    const BROKEN_STAGE: &str = "bzi 1\n@\n";

    fn bind_entry(session: &Session, entry: &Path, control: &SessionControl) -> SessionReceipt {
        let snapshot = DiskRecipeSnapshot::load(entry, &[], session.budget(), control).unwrap();
        let mut control = control.clone();
        control.input_paths = snapshot.input_paths().map(Path::to_owned).collect();
        let first = session
            .execute_edit_with_baseline_plan(
                EditRequest::new(
                    "external-sync",
                    session.head(&control).unwrap().expected(),
                    vec![],
                ),
                &control,
                false,
                |_| {
                    Ok(
                        BaselineEditPlan::new(vec![snapshot.replacement.clone()], None)
                            .with_disk_recipe(Some(snapshot.binding.clone())),
                    )
                },
            )
            .unwrap();
        assert!(first.committed, "{:?}", first.gate_failures);
        first
    }

    fn write_stage(id: &str, head: &SessionHead, content: &str) -> EditRequest {
        EditRequest::new(
            id,
            head.expected(),
            vec![EditOp::WriteModule {
                path: "./stage.bzi".into(),
                content: content.into(),
            }],
        )
    }

    #[test]
    fn malformed_module_overlay_reports_the_same_diagnostic_as_disk_observation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let entry = root.join("main.bzi");
        let module = root.join("stage.bzi");
        fs::write(&entry, MAIN).unwrap();
        fs::write(&module, FIRST_STAGE).unwrap();
        let session = Session::new(FsStore::init(root.join("session")).unwrap());
        let control = SessionControl::default();
        let first = bind_entry(&session, &entry, &control);
        let binding = session.disk_recipe_state(&control).unwrap().1.unwrap();

        fs::write(&module, BROKEN_STAGE).unwrap();
        let DiskRecipeObservation::Invalid {
            diagnostic,
            fingerprint,
        } = DiskRecipeSnapshot::observe(&entry, Some(&binding), session.budget(), &control)
            .unwrap()
        else {
            panic!("expected a broken module")
        };
        let observed = diagnostic.into_receipt(first.head.clone(), &fingerprint);
        fs::write(&module, FIRST_STAGE).unwrap();

        let rejected = session
            .execute_module_edit(
                write_stage("bad-overlay", &first.head, BROKEN_STAGE),
                &entry,
                &control,
            )
            .unwrap();
        assert!(!rejected.committed);
        assert_eq!(
            rejected.data["diagnostics"],
            json!([{
                "file":"stage.bzi", "line":2, "column":1,
                "code":"bzi.syntax_error", "message":"unexpected text character"
            }])
        );
        assert_eq!(rejected.gate_failures, observed.gate_failures);
        assert_eq!(rejected.head, first.head);
        assert_eq!(
            session.disk_recipe_state(&control).unwrap(),
            (first.head, Some(binding))
        );
        assert_eq!(fs::read_to_string(module).unwrap(), FIRST_STAGE);
        assert_eq!(fs::read_to_string(entry).unwrap(), MAIN);
    }

    #[test]
    fn repeated_module_repair_has_the_same_revision_after_undo_redo_and_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let entry = root.join("main.bzi");
        let module = root.join("stage.bzi");
        let store = root.join("session");
        fs::write(
            &entry,
            concat!(
                "bzi 1\nuse \"./stage.bzi\" as stage\nbody = stage.make()\n",
                "texture dot = svg { path: \"dot.svg\", width: 2, height: 2 }\n",
                "material ink { base_color_texture: { texture: dot } }\n",
                "node { source: body, material: ink }\n",
            ),
        )
        .unwrap();
        const SVG: &str =
            "<svg width='2' height='2'><circle cx='1' cy='1' r='1' fill='red'/></svg>";
        fs::write(root.join("dot.svg"), SVG).unwrap();
        fs::write(&module, FIRST_STAGE).unwrap();
        let mut control = SessionControl::default();
        control.asset_root = Some(root.clone());
        let session = Session::new(FsStore::init(&store).unwrap());
        let first = bind_entry(&session, &entry, &control);
        assert_eq!(first.head.commit_seq, 1);
        let undo = |id: &str, head: &SessionHead| {
            let undone = session
                .execute(
                    SessionRequest::History(HistoryRequest::Undo {
                        request_id: id.into(),
                        expected_head: head.expected(),
                        message: None,
                    }),
                    &control,
                )
                .unwrap();
            assert!(undone.committed && undone.head.recipe_rev.is_none());
            undone.head
        };

        fs::write(&module, BROKEN_STAGE).unwrap();
        let second = undo("undo-sync", &first.head);
        assert_eq!(second.commit_seq, 2);
        let third = session
            .execute_module_edit(
                write_stage("repair", &second, REPAIRED_STAGE),
                &entry,
                &control,
            )
            .unwrap();
        assert!(third.committed, "{:?}", third.gate_failures);
        assert_eq!(third.head.commit_seq, 3);
        let fourth = undo("undo-repair", &third.head);
        assert_eq!(fourth.commit_seq, 4);
        let fifth = session
            .execute(
                SessionRequest::History(HistoryRequest::Redo {
                    request_id: "redo-repair".into(),
                    expected_head: fourth.expected(),
                    message: None,
                }),
                &control,
            )
            .unwrap();
        assert_eq!(fifth.head.commit_seq, 5);
        assert_eq!(fifth.head.recipe_rev, third.head.recipe_rev);
        fs::write(&module, BROKEN_STAGE).unwrap();
        // Recapture a byte-identical dependency from a different filesystem object as well.
        fs::rename(root.join("dot.svg"), root.join("original-dot.svg")).unwrap();
        fs::write(root.join("dot.svg"), SVG).unwrap();
        drop(session);

        let session = Session::new(FsStore::open(&store).unwrap());
        let sixth = session
            .execute_module_edit(
                write_stage("repair-again", &fifth.head, REPAIRED_STAGE),
                &entry,
                &control,
            )
            .unwrap();
        assert!(sixth.committed, "{:?}", sixth.gate_failures);
        assert_eq!(sixth.head.commit_seq, 6);
        assert_eq!(fs::read_to_string(module).unwrap(), REPAIRED_STAGE);
        session.gc(&control).unwrap();
        let third_target = RevisionTarget::Commit(third.head.head_commit.unwrap());
        #[cfg(unix)]
        for target in [
            third_target.clone(),
            RevisionTarget::Commit(fifth.head.head_commit.unwrap()),
        ] {
            // Both the original commit and the redo still protect the asset they captured.
            let error = session
                .materialize_generated(
                    &[target],
                    &baozi_session::MaterializeSpec {
                        output_dir: root.clone(),
                        overwrite: true,
                        target_filenames: Default::default(),
                    },
                    &[(
                        "original-dot.svg".into(),
                        baozi_core::SharedBytes::from(&b"new output"[..]),
                    )],
                    &{
                        let mut session_control = SessionControl::default();
                        session_control.export_root = Some(root.clone());
                        session_control
                    },
                )
                .unwrap_err();
            assert_eq!(error.kind, baozi_session::SessionErrorKind::PathExcluded);
        }
        let diff = session
            .execute(
                SessionRequest::Query(QueryKind::Diff {
                    against: third_target,
                    revision: RevisionTarget::Commit(sixth.head.head_commit.unwrap()),
                }),
                &control,
            )
            .unwrap();
        assert_eq!(diff.changed_parts, Some(ChangedParts::default()));
        assert_eq!(third.head.recipe_rev, sixth.head.recipe_rev);
        assert_eq!(diff.data["equal"], true);
    }

    #[test]
    fn a_broken_entry_fingerprints_both_previously_loaded_and_new_imports() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let entry = dir.join("main.bzi");
        let rotor = dir.join("rotor.bzi");
        fs::write(
            &rotor,
            "bzi 1\npart make() -> shape { box(1cm, 1cm, 1cm) }\n",
        )
        .unwrap();
        fs::write(
            &entry,
            "bzi 1\nuse \"./rotor.bzi\" as rotor\nbody = rotor.make()\nnode { source: body }\n",
        )
        .unwrap();
        let budget = SessionBudget::default();
        let control = SessionControl::default();
        let binding = DiskRecipeSnapshot::load(&entry, &[], &budget, &control)
            .unwrap()
            .binding;
        assert_eq!(binding.module_paths, ["rotor.bzi"]);
        let mut legacy = serde_json::to_value(&binding).unwrap();
        legacy.as_object_mut().unwrap().remove("module_paths");
        let legacy: DiskRecipeBinding = serde_json::from_value(legacy).unwrap();
        assert!(legacy.module_paths.is_empty());
        assert!(matches!(
            DiskRecipeSnapshot::observe(&entry, Some(&legacy), &budget, &control).unwrap(),
            DiskRecipeObservation::Unchanged
        ));

        fs::create_dir(dir.join("nested")).unwrap();
        let wrapper = dir.join("nested/wrapper.bzi");
        let leaf = dir.join("leaf.bzi");
        let ignored = dir.join("ignored.bzi");
        fs::write(&leaf, b"bzi 1\n\xff").unwrap();
        fs::write(&wrapper, "bzi 1\nuse \"../leaf.bzi\" as leaf\n").unwrap();
        fs::write(
            &entry,
            concat!(
                "bzi 1\n@\n",
                "use \"./nested/wrapper.bzi\" as wrapper; # use \"./ignored.bzi\" as ignored\n",
                "let comment = \";use \\\"./ignored.bzi\\\"\"\n",
            ),
        )
        .unwrap();
        let observe = || {
            let DiskRecipeObservation::Invalid {
                fingerprint,
                diagnostic,
            } = DiskRecipeSnapshot::observe(&entry, Some(&binding), &budget, &control).unwrap()
            else {
                panic!("expected a broken entry");
            };
            assert_eq!(diagnostic.file, "main.bzi");
            assert_eq!((diagnostic.line, diagnostic.column), (Some(2), Some(1)));
            assert_eq!(diagnostic.message, "unexpected text character");
            fingerprint
        };
        let first = observe();
        assert_ne!(first, binding.fingerprint);
        fs::write(&ignored, "bzi 1\n").unwrap();
        assert_eq!(first, observe());
        fs::write(&rotor, "bzi 1\n@").unwrap();
        let second = observe();
        assert_ne!(first, second);
        fs::write(&leaf, b"bzi 1\n\xfe").unwrap();
        assert_ne!(second, observe());
    }

    #[cfg(unix)]
    #[test]
    fn the_fallback_ignores_symlinks_and_imports_outside_the_entry_directory() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let dir = parent.join("workspace");
        fs::create_dir(&dir).unwrap();
        let entry = dir.join("main.bzi");
        let outside = parent.join("outside.bzi");
        fs::write(&outside, "bzi 1\n").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("alias.bzi")).unwrap();
        fs::write(
            &entry,
            concat!(
                "bzi 1\n@\n",
                "use \"./alias.bzi\" as alias\n",
                "use \"../outside.bzi\" as outside\n"
            ),
        )
        .unwrap();
        let observe = || {
            let DiskRecipeObservation::Invalid { fingerprint, .. } = DiskRecipeSnapshot::observe(
                &entry,
                None,
                &SessionBudget::default(),
                &SessionControl::default(),
            )
            .unwrap() else {
                panic!("expected a broken entry");
            };
            fingerprint
        };
        let first = observe();
        fs::write(&outside, "bzi 1\n@\n").unwrap();
        assert_eq!(first, observe());
    }
}
