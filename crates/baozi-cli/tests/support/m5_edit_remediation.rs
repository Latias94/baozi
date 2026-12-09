use std::cell::Cell;
use std::sync::mpsc;
use std::time::Duration;

use baozi::session::{
    AssetIngest, BaoziSessionHost, EditOp, EditRequest, ExpectedHead, FsStore, HistoryRequest,
    ImportPolicyRecord, MemoryStore, RecipeRevision, Session, SessionBudget, SessionControl,
    SessionError, SessionRequest,
};
use serde_json::{json, value::to_raw_value};

use super::{apply_box, block, exit, expected, run, session, write_recipe};

#[test]
fn set_replays_on_the_original_baseline_after_template_detachment() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let mut recipe = block();
    recipe["params"] = json!({"width": {"type": "float", "default": 1}});
    recipe["defs"]["block"]["size"][0] = json!({"$param": "width"});
    write_recipe(dir, "template.bzi", &recipe);
    let initial = session(dir, &["session", "apply", "template.bzi", "--init"], 0);
    let force = [
        "session",
        "edit",
        "--set",
        "param.width=2",
        "--request-id",
        "width",
    ];
    let first = session(dir, &force, 0);
    let head = expected(&first["head"]);
    let exact = [
        "session",
        "edit",
        "--set",
        "param.width=3",
        "--request-id",
        "exact-width",
        "--expected-head",
        &head,
    ];
    let second = session(dir, &exact, 0);
    let detached = session(
        dir,
        &["session", "edit", "--set", "defs.block.size.1=2m"],
        0,
    );

    assert_eq!(first["baseline_head"], initial["head"]);
    assert_eq!(second["baseline_head"], first["head"]);
    for (args, original) in [(&force[..], &first), (&exact[..], &second)] {
        let replayed = session(dir, args, 0);
        assert_eq!(replayed["replayed"], true);
        assert_eq!(replayed["head"], original["head"]);
        assert_eq!(replayed["baseline_head"], original["baseline_head"]);
        assert_eq!(replayed["current_head"], detached["head"]);
    }
    // ForceLatest and an exact precondition naming the same baseline are different intents.
    let initial_expected = expected(&initial["head"]);
    let changed_expected = [&force[..], &["--expected-head", &initial_expected][..]].concat();
    assert_eq!(
        session(dir, &changed_expected, 1)["error_kind"],
        "idempotency_conflict"
    );
    let mut changed_value = force;
    changed_value[3] = "param.width=4";
    assert_eq!(
        session(dir, &changed_value, 1)["error_kind"],
        "idempotency_conflict"
    );

    // Demote the receipts without producing hundreds of unrelated CLI commits.
    let root = dir.canonicalize().unwrap().join("work");
    let engine = Session::new(FsStore::open(&root).unwrap()).with_budget({
        let mut session_budget = SessionBudget::default();
        session_budget.max_retained_receipts = 0;
        session_budget
    });
    engine
        .execute(
            SessionRequest::History(HistoryRequest::CheckpointCreate {
                request_id: "demote".into(),
                expected_head: ExpectedHead::ForceLatest,
                name: "detached".into(),
                note: None,
                overwrite: false,
            }),
            &SessionControl::default(),
        )
        .unwrap();
    let expired = session(dir, &force, 1);
    assert_eq!(expired["error_kind"], "idempotency_expired");
    assert_eq!(expired["original_commit_seq"], first["head"]["commit_seq"]);
    assert_eq!(expired["original_commit_id"], first["head"]["head_commit"]);

    assert_eq!(
        session(dir, &changed_value, 1)["error_kind"],
        "idempotency_conflict"
    );
}

#[test]
fn baseline_edit_replays_a_concurrent_winner_on_a_newer_baseline() {
    let engine = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let apply = EditRequest::new(
        "initial",
        ExpectedHead::ForceLatest,
        vec![EditOp::ReplaceRecipe {
            recipe: to_raw_value(&block()).unwrap(),
            params: Default::default(),
            refresh_assets: false,
        }],
    );
    assert!(
        engine
            .execute(SessionRequest::Edit(apply), &control)
            .unwrap()
            .committed
    );
    let request = || EditRequest::new("concurrent", ExpectedHead::ForceLatest, Vec::new());
    let resolve = |revision: Option<&RecipeRevision>| -> Result<Vec<EditOp>, SessionError> {
        let recipe = revision.unwrap().recipe(&engine.budget().model)?;
        let prefix = recipe.name.as_deref().unwrap_or("initial");
        Ok(vec![EditOp::SetName {
            name: Some(format!("{prefix} edited")),
        }])
    };
    let timeout = Duration::from_secs(10);
    let (captured, wait_for_baseline) = mpsc::channel();
    let (resume, wait_for_winner) = mpsc::channel();
    std::thread::scope(|scope| {
        let (engine, control, resolve) = (&engine, &control, &resolve);
        let delayed = scope.spawn(move || {
            let first_call = Cell::new(true);
            engine
                .execute_edit_with_baseline(request(), control, false, |revision| {
                    if first_call.replace(false) {
                        captured.send(()).unwrap();
                        wait_for_winner.recv_timeout(timeout).unwrap();
                    }
                    resolve(revision)
                })
                .unwrap()
        });
        wait_for_baseline.recv_timeout(timeout).unwrap();
        let advance = EditRequest::new(
            "advance",
            ExpectedHead::ForceLatest,
            vec![EditOp::SetName {
                name: Some("newer".into()),
            }],
        );
        let baseline = engine
            .execute(SessionRequest::Edit(advance), control)
            .unwrap();
        assert!(baseline.committed);
        let winner = engine
            .execute_edit_with_baseline(request(), control, false, resolve)
            .unwrap();
        assert!(winner.committed);
        resume.send(()).unwrap();
        let replayed = delayed.join().unwrap();
        assert!(replayed.replayed);
        assert_eq!(replayed.baseline_head, Some(baseline.head));
        assert_eq!(replayed.head, winner.head);
    });
}

#[test]
fn set_previews_parameter_changes_and_patches_a_new_array_element() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let mut recipe = block();
    recipe["params"] = json!({"offset": {"type": "float", "default": 0}});
    recipe["defs"]["group.with.dots"] = json!({
        "op": "group",
        "children": [{"source": "block", "name": "original", "transform": {"translate": [{"$param": "offset"}, 0, 0]}}]
    });
    recipe["roots"] = json!([{"source": "group.with.dots"}]);
    write_recipe(dir, "group.bzi", &recipe);
    session(dir, &["session", "apply", "group.bzi", "--init"], 0);
    let edit = [
        "session",
        "edit",
        "--request-id",
        "extend",
        "--set",
        "param.offset=2",
        "--set",
        r#"defs.group.with.dots./children/+= {"source":"block","name":"added","transform":{"translate":[5,0,0]}}"#,
        "--set",
        "defs.group.with.dots./children/1/transform/translate/0=750cm",
    ];
    let committed = session(dir, &edit, 0);
    let inspected = session(dir, &["session", "inspect", "--part", "group.with.dots"], 0);
    let children = inspected["data"]["definition"]["children"]
        .as_array()
        .unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0]["transform"]["translate"][0].as_f64(), Some(2.0));
    assert_eq!(children[1]["name"], "added");
    assert_eq!(children[1]["transform"]["translate"][0].as_f64(), Some(7.5));
    assert_eq!(committed["changed_parts"]["template_changed"], true);

    let replayed = session(dir, &edit, 0);
    assert_eq!(replayed["replayed"], true);
    assert_eq!(replayed["head"], committed["head"]);
}

#[test]
fn edit_validation_defaults_to_lenient_and_import_policy_is_inherited() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let import_strict = || {
        session(dir, &["session", "inspect"], 0)["data"]["revision"]["import_policy"]["strict"]
            .as_bool()
            .unwrap()
    };
    let default = apply_box(dir, &[]);
    assert!(!import_strict());
    let edit = [
        "session",
        "edit",
        "--ops-json",
        r#"[{"op":"set_name","name":"edited"}]"#,
    ];
    let strict = session(dir, &[&edit[..], &["--strict"]].concat(), 0);
    assert!(import_strict());
    assert_ne!(default["audit_profile_key"], strict["audit_profile_key"]);

    let no_strict = session(dir, &[&edit[..], &["--no-strict"]].concat(), 0);
    assert_ne!(no_strict["audit_profile_key"], strict["audit_profile_key"]);
    assert!(import_strict());
    let inherited = session(dir, &edit, 0);
    assert_eq!(
        inherited["audit_profile_key"],
        no_strict["audit_profile_key"]
    );
    assert!(import_strict());
}

#[test]
fn gltf_preset_edits_use_the_transaction_baseline_and_keep_format_requirements() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path().canonicalize().unwrap();
    let engine = Session::new(FsStore::init(dir.join("work")).unwrap()).with_host(BaoziSessionHost);
    let control = SessionControl::default();
    let seed = |id, format| {
        let mut recipe = block();
        recipe["defs"]["scan"] = json!({"op": "external_part", "logical_ref": "scan.obj"});
        let mut request = EditRequest::new(
            id,
            ExpectedHead::ForceLatest,
            vec![EditOp::ReplaceRecipe {
                recipe: to_raw_value(&recipe).unwrap(),
                params: Default::default(),
                refresh_assets: false,
            }],
        );
        request.asset_ingest = Some({
            let mut asset_ingest = AssetIngest::default();
            asset_ingest.files = [(
                "scan.obj".into(),
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
            )]
            .into();
            asset_ingest
        });
        request.import_policy = Some({
            let mut import_policy_record = ImportPolicyRecord::default();
            import_policy_record.required_formats = vec![String::from(format)];
            import_policy_record
        });
        assert!(
            engine
                .execute(SessionRequest::Edit(request), &control)
                .unwrap()
                .committed
        );
    };
    seed("seed", "obj");
    let policy =
        || session(&dir, &["session", "inspect"], 0)["data"]["revision"]["import_policy"].clone();
    assert_eq!(policy()["explicit_required_formats"], json!(["obj"]));
    write_recipe(&dir, "box.bzi", &block());
    let edit = ["session", "edit", "--set", "defs.block.size.0=2"];
    let exact_flags = ["--gltf-strict-preset", "exact"];
    let rejected = session(&dir, &[&edit[..], &exact_flags].concat(), 1);
    assert_eq!(rejected["error_kind"], "invalid_request");
    assert!(rejected["message"].as_str().unwrap().contains("strict"));
    exit(
        &run(
            &dir,
            &[
                &edit[..],
                &["--session", "work", "--no-strict"],
                &exact_flags,
            ]
            .concat(),
        ),
        2,
    );

    let apply = [
        "session",
        "apply",
        "box.bzi",
        "--strict",
        "--request-id",
        "strict-apply",
    ];
    let strict = session(&dir, &apply, 0);
    assert_eq!(policy()["gltf_strict_preset"], "khronos_validator");
    assert_eq!(policy()["required_formats"], json!(["obj"]));
    assert_eq!(policy()["image_load_policy"], "load");

    let exact_edit = [&edit[..], &exact_flags, &["--request-id", "exact-edit"]].concat();
    let exact = session(&dir, &exact_edit, 0);
    assert_ne!(exact["audit_profile_key"], strict["audit_profile_key"]);
    assert_eq!(policy()["gltf_strict_preset"], "exact");
    assert_eq!(policy()["required_formats"], json!(["obj"]));
    let inherited = session(&dir, &edit, 0);
    assert_eq!(inherited["audit_profile_key"], exact["audit_profile_key"]);
    let khronos = session(
        &dir,
        &[
            "session",
            "apply",
            "box.bzi",
            "--strict",
            "--gltf-strict-preset",
            "khronos-validator",
        ],
        0,
    );
    assert_eq!(khronos["audit_profile_key"], strict["audit_profile_key"]);

    seed("advance", "ply");
    for (args, original) in [(&apply[..], strict), (&exact_edit, exact)] {
        let replay = session(&dir, args, 0);
        assert_eq!(replay["replayed"], true);
        assert_eq!(replay["baseline_head"], original["baseline_head"]);
        assert_eq!(replay["head"], original["head"]);
    }
    assert_eq!(policy()["required_formats"], json!(["obj", "ply"]));
    assert_eq!(policy()["explicit_required_formats"], json!(["ply"]));
    assert_eq!(policy()["strict"], false);
}

#[test]
fn edit_message_is_part_of_the_replayed_receipt_and_history() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let applied = apply_box(dir, &["--message", "Create the base"]);
    assert_eq!(applied["data"]["message"], "Create the base");
    let mut edit = [
        "session",
        "edit",
        "--set",
        "defs.block.size.0=2m",
        "--request-id",
        "labelled",
        "--message",
        "Widen the base",
    ];
    let committed = session(dir, &edit, 0);
    let replayed = session(dir, &edit, 0);
    assert_eq!(committed["data"]["message"], "Widen the base");
    assert_eq!(replayed["data"]["message"], committed["data"]["message"]);
    assert_eq!(replayed["head"], committed["head"]);
    assert_eq!(replayed["replayed"], true);

    edit[7] = "Another message";
    assert_eq!(session(dir, &edit, 1)["error_kind"], "idempotency_conflict");
    let log = session(dir, &["session", "log"], 0);
    assert_eq!(
        log["data"]["commits"][0]["commit_id"],
        committed["head"]["head_commit"]
    );
    assert_eq!(log["data"]["commits"][0]["message"], "Widen the base");
    assert_eq!(log["data"]["commits"][1]["message"], "Create the base");
}
