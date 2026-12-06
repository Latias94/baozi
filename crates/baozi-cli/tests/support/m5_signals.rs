use std::fs::{self, File};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{apply_box, command, json_output, session};

fn spawn_edit(dir: &Path, extra: &[&str]) -> Child {
    command(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--json",
            "--ops-json",
            r#"[{"op":"set_name","name":"Interrupted edit"}]"#,
        ],
    )
    .args(extra)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap()
}

fn wait_until(child: &mut Child, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "edit exited before reaching the lock boundary"
        );
        assert!(
            Instant::now() < deadline,
            "edit did not reach the lock boundary"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn count_objects(root: &Path) -> usize {
    fs::read_dir(root.join("objects"))
        .unwrap()
        .map(|entry| fs::read_dir(entry.unwrap().path()).unwrap().count())
        .sum()
}

#[test]
fn sigkill_between_staging_and_head_publish_recovers_the_previous_commit() {
    let temporary = tempfile::tempdir().unwrap();
    let dir = temporary.path();
    let applied = apply_box(dir, &[]);
    let root = dir.join("work");
    let durable_head = fs::read(root.join("HEAD")).unwrap();
    let original_objects = count_objects(&root);
    let commit_lock = File::open(root.join("COMMIT.lock")).unwrap();
    commit_lock.lock_shared().unwrap();
    let mut child = spawn_edit(dir, &["--request-id", "retry-after-kill"]);
    wait_until(&mut child, || count_objects(&root) > original_objects);
    child.kill().unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(9));
    drop(commit_lock);

    assert_eq!(fs::read(root.join("HEAD")).unwrap(), durable_head);
    let recovered = session(dir, &["session", "recover"], 0);
    assert_eq!(recovered["head"], applied["head"]);
    assert_eq!(count_objects(&root), original_objects);
    let retry = session(
        dir,
        &[
            "session",
            "edit",
            "--request-id",
            "retry-after-kill",
            "--ops-json",
            r#"[{"op":"set_name","name":"Interrupted edit"}]"#,
        ],
        0,
    );
    assert_eq!(retry["head"]["commit_seq"], 2);
    assert_eq!(retry["replayed"], false);
}

#[test]
fn post_commit_publication_failure_and_sigint_preserve_committed_receipt() {
    for interrupt in [false, true] {
        let temporary = tempfile::tempdir().unwrap();
        let dir = temporary.path();
        let applied = apply_box(dir, &["--out", "initial.glb", "--no-strict"]);
        let root = dir.join("work");
        let initial_head = fs::read(root.join("HEAD")).unwrap();
        let lock = File::options()
            .read(true)
            .write(true)
            .open(root.join("MATERIALIZE.lock"))
            .unwrap();
        lock.lock().unwrap();
        let mut child = spawn_edit(dir, &["--out", "late.glb", "--no-strict"]);
        wait_until(&mut child, || {
            fs::read(root.join("HEAD")).unwrap() != initial_head
        });
        let output = if interrupt {
            assert!(
                Command::new("kill")
                    .args(["-INT", &child.id().to_string()])
                    .status()
                    .unwrap()
                    .success()
            );
            let output = child.wait_with_output().unwrap();
            drop(lock);
            output
        } else {
            fs::write(dir.join("late.glb"), b"other writer").unwrap();
            drop(lock);
            child.wait_with_output().unwrap()
        };
        let receipt = json_output(&output, if interrupt { 130 } else { 1 });
        assert_eq!(receipt["committed"], true);
        assert_eq!(receipt["baseline_head"], applied["head"]);
        assert_eq!(receipt["head"]["commit_seq"], 2);
        assert_eq!(receipt["materialization"]["status"], "failed");
        let expected_error = if interrupt {
            "cancelled"
        } else {
            "materialization_conflict"
        };
        assert_eq!(
            receipt["materialization"]["error"]["kind"],
            Value::String(expected_error.into())
        );
        if interrupt {
            assert!(!dir.join("late.glb").exists());
        } else {
            assert_eq!(fs::read(dir.join("late.glb")).unwrap(), b"other writer");
        }
        assert_eq!(
            session(dir, &["session", "status"], 0)["head"],
            receipt["head"]
        );
    }
}
