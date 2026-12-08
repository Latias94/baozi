use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{apply_box, block, expected, json_output, run, session, write_recipe};

#[track_caller]
fn apply_dry_run(dir: &Path, root: &str, code: i32) -> Value {
    json_output(
        &run(
            dir,
            &[
                "session",
                "apply",
                "box.bzi",
                "--init",
                "--dry-run",
                "--session",
                root,
                "--json",
            ],
        ),
        code,
    )
}

#[cfg(unix)]
#[test]
fn dry_run_works_with_a_symlink_in_tmpdir() {
    use std::os::unix::fs::symlink;

    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    fs::create_dir_all(dir.join("real/temp")).unwrap();
    symlink("real", dir.join("alias")).unwrap();
    write_recipe(dir, "box.bzi", &block());
    let output = super::command(
        dir,
        &[
            "session",
            "apply",
            "box.bzi",
            "--init",
            "--dry-run",
            "--session",
            "work",
            "--out",
            "planned.glb",
            "--no-strict",
            "--json",
        ],
    )
    .env("TMPDIR", dir.join("alias/temp"))
    .output()
    .unwrap();
    let preview = json_output(&output, 0);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["head"]["commit_seq"], 0);
    assert_eq!(
        preview["data"]["planned_artifacts"][0]["filename"],
        "planned.glb"
    );
    assert!(
        fs::read_dir(dir.join("real/temp"))
            .unwrap()
            .next()
            .is_none()
    );
    assert!(!dir.join("work").exists());
    assert!(!dir.join("planned.glb").exists());
}

#[test]
fn dry_run_init_requires_a_directory_with_existing_ancestors() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    write_recipe(dir, "box.bzi", &block());
    fs::write(dir.join("file"), b"not a directory").unwrap();
    for root in ["missing/leaf", "file", "file/leaf"] {
        let rejected = apply_dry_run(dir, root, 1);
        assert_eq!(rejected["code"], "path_excluded", "{root}: {rejected}");
    }
    assert!(!dir.join("missing").exists());

    fs::create_dir(dir.join("empty")).unwrap();
    let empty = apply_dry_run(dir, "empty/./", 0);
    assert_eq!(empty["head"]["commit_seq"], 0);
    assert!(fs::read_dir(dir.join("empty")).unwrap().next().is_none());
    let missing_leaf = apply_dry_run(dir, "empty/../work", 0);
    assert_eq!(missing_leaf["head"]["commit_seq"], 0);
    assert!(!dir.join("work").exists());
}

#[cfg(unix)]
#[test]
fn dry_run_init_rejects_symlink_leaves_and_ancestors() {
    use std::os::unix::fs::symlink;

    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    write_recipe(dir, "box.bzi", &block());
    fs::create_dir(dir.join("real")).unwrap();
    symlink("real", dir.join("alias")).unwrap();
    symlink("missing", dir.join("dangling")).unwrap();
    for root in ["alias", "dangling", "alias/leaf", "alias/../leaf"] {
        let rejected = apply_dry_run(dir, root, 1);
        assert_eq!(rejected["code"], "path_excluded", "{root}: {rejected}");
    }
    assert!(!dir.join("missing").exists());
    assert!(!dir.join("leaf").exists());
    assert!(fs::read_dir(dir.join("real")).unwrap().next().is_none());
}

fn store_contents(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let content = if fs::symlink_metadata(&path).unwrap().is_dir() {
            pending.extend(
                fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            None
        } else {
            Some(fs::read(&path).unwrap())
        };
        entries.insert(path, content);
    }
    entries
}

#[test]
fn dry_run_build_uses_shared_maintenance_on_a_read_only_store() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let applied = apply_box(dir, &[]);
    let root = dir.join("work");
    let before = store_contents(&root);
    let mut permissions = Vec::new();
    for (path, content) in &before {
        if cfg!(windows) && content.is_none() {
            continue;
        }
        let original = fs::metadata(path).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(path, read_only).unwrap();
        permissions.push((path, original));
    }
    let maintenance = File::open(root.join("MAINT.lock")).unwrap();
    maintenance.lock_shared().unwrap();
    let output = run(
        dir,
        &[
            "session",
            "build",
            "--dry-run",
            "--session",
            "work",
            "--out",
            "new/model.glb",
            "--json",
        ],
    );
    drop(maintenance);
    for (path, original) in permissions {
        fs::set_permissions(path, original).unwrap();
    }
    let preview = json_output(&output, 0);
    assert_eq!(preview["head"], applied["head"]);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["committed"], false);
    assert_eq!(preview["artifacts"], json!([]));
    assert_eq!(
        preview["data"]["planned_artifacts"][0]["filename"],
        "model.glb"
    );
    assert_eq!(store_contents(&root), before);
    assert!(!dir.join("new").exists());
}

#[test]
fn dry_run_preflights_store_destinations_and_protected_inputs() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    write_recipe(dir, "box.bzi", &block());
    let uncreated = session(
        dir,
        &[
            "session",
            "apply",
            "box.bzi",
            "--init",
            "--dry-run",
            "--overwrite",
            "--out",
            "work/inside.glb",
        ],
        1,
    );
    assert_eq!(uncreated["code"], "path_excluded");
    assert!(!dir.join("work").exists());

    let applied = apply_box(dir, &[]);
    let inside = session(
        dir,
        &[
            "session",
            "build",
            "--dry-run",
            "--overwrite",
            "--out",
            "work/inside.glb",
        ],
        1,
    );
    assert_eq!(inside["code"], "path_excluded");
    assert!(!dir.join("work/inside.glb").exists());
    let ops = br#"[{"op":"set_name","name":"Candidate"}]"#;
    fs::write(dir.join("ops.glb"), ops).unwrap();
    let input = session(
        dir,
        &[
            "session",
            "edit",
            "--ops-file",
            "ops.glb",
            "--dry-run",
            "--overwrite",
            "--out",
            "ops.glb",
            "--no-strict",
        ],
        1,
    );
    assert_eq!(input["code"], "path_excluded");
    assert_eq!(fs::read(dir.join("ops.glb")).unwrap().as_slice(), ops);
    assert_eq!(
        session(dir, &["session", "status"], 0)["head"],
        applied["head"]
    );
}

#[test]
fn dry_run_replays_artifact_metadata_at_the_observed_tip() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let flags = [
        "--out",
        "model.glb",
        "--no-strict",
        "--request-id",
        "publish",
    ];
    let published = apply_box(dir, &flags);
    let latest = session(dir, &["session", "checkpoint", "latest"], 0);
    fs::remove_file(dir.join("model.glb")).unwrap();

    let preview = apply_box(dir, &[flags.as_slice(), &["--dry-run"]].concat());
    assert_eq!(preview["head"], latest["head"]);
    assert_eq!(preview["current_head"], latest["head"]);
    assert_eq!(preview["baseline_head"], published["baseline_head"]);
    assert_eq!(preview["replayed"], true);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["committed"], false);
    assert_eq!(preview["artifacts"], json!([]));
    let artifact = &published["artifacts"][0];
    assert_eq!(
        preview["data"]["planned_artifacts"],
        json!([{
            "filename": "model.glb", "role": artifact["role"],
            "byte_len": artifact["byte_len"], "sha256": artifact["sha256"],
        }])
    );
    assert!(!dir.join("model.glb").exists());
}

#[test]
fn checkpoint_overwrite_replays_and_participates_in_idempotency() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    apply_box(dir, &[]);
    session(dir, &["session", "checkpoint", "mark", "--note", "old"], 0);
    let edited = session(
        dir,
        &["session", "edit", "--set", "defs.block./size/0=2m"],
        0,
    );
    let baseline = expected(&edited["head"]);
    let args = [
        "session",
        "checkpoint",
        "mark",
        "--note",
        "updated",
        "--request-id",
        "replace-mark",
        "--expected-head",
        &baseline,
    ];
    let overwrite = [args.as_slice(), &["--overwrite"]].concat();
    let replacement = session(dir, &overwrite, 0);
    assert_eq!(replacement["committed"], true);
    assert_eq!(replacement["head"]["commit_seq"], 4);
    let listed = session(dir, &["session", "checkpoint", "--list"], 0);
    let record = &listed["data"]["checkpoints"]["mark"];
    assert_eq!(record["note"], "updated");
    assert_eq!(record["commit_seq"], edited["head"]["commit_seq"]);
    let replay = session(dir, &overwrite, 0);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["head"], replacement["head"]);
    let conflict = session(dir, &args, 1);
    assert_eq!(conflict["code"], "idempotency_conflict");
    assert_eq!(conflict["head"], replacement["head"]);
}

#[test]
fn history_messages_survive_reopen_and_idempotent_replay() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    apply_box(dir, &[]);
    let undo = [
        "session",
        "undo",
        "--request-id",
        "undo-msg",
        "--message",
        "Remove body",
    ];
    let undone = session(dir, &undo, 0);
    let rollback = [
        "session",
        "rollback",
        "--commit",
        "1",
        "--request-id",
        "rollback-msg",
        "--message",
        "Restore body",
    ];
    let restored = session(dir, &rollback, 0);
    assert_eq!(undone["data"]["message"], "Remove body");
    assert_eq!(restored["data"]["message"], "Restore body");
    let log = session(dir, &["session", "log", "--limit", "2"], 0);
    assert_eq!(log["data"]["commits"][0]["message"], "Restore body");
    assert_eq!(log["data"]["commits"][1]["message"], "Remove body");
    let replay = session(dir, &undo, 0);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["data"]["message"], "Remove body");
    let replay = session(dir, &rollback, 0);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["data"]["message"], "Restore body");

    let mut changed = undo;
    *changed.last_mut().unwrap() = "Different message";
    let conflict = session(dir, &changed, 1);
    assert_eq!(conflict["code"], "idempotency_conflict");
    assert_eq!(conflict["head"], restored["head"]);
}

#[cfg(unix)]
#[test]
fn sigint_cancels_cli_while_store_open_waits_for_commit_lock() {
    use std::fs::TryLockError;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    super::init(dir);
    let root = dir.join("work");
    let commit = File::open(root.join("COMMIT.lock")).unwrap();
    commit.lock().unwrap();
    let maintenance = File::open(root.join("MAINT.lock")).unwrap();
    let mut child = super::command(dir, &["session", "status", "--session", "work", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Open holds a shared maintenance lock while it waits to read HEAD.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match maintenance.try_lock() {
            Err(TryLockError::WouldBlock) => break,
            Ok(()) => maintenance.unlock().unwrap(),
            Err(error) => panic!("maintenance lock probe failed: {error}"),
        }
        assert!(
            child.try_wait().unwrap().is_none(),
            "CLI exited during open"
        );
        assert!(Instant::now() < deadline, "CLI did not reach store open");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("CLI did not cancel while the commit lock was held");
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    drop(commit);
    let cancelled = json_output(&output, 130);
    assert_eq!(cancelled["code"], "cancelled");
    assert_eq!(cancelled["committed"], false);
    assert!(cancelled["head"].is_null());
}
