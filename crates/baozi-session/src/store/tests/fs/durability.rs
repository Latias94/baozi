use std::fs::{self, File};
use std::io::{self, Write};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::history::{CommitAction, HeadManifest};
use crate::{CancellationToken, ExpectedHead, HistoryRequest, Session, SessionRequest};

use super::{
    FaultPoint, Fixture, FsStore, ObjectKind, SessionControl, SessionErrorKind, Store, artifact,
    commit_record, lock_file, object_id, publish_record, sha256_hex,
};

#[test]
fn copied_object_is_private_and_competing_installs_wait_for_the_same_lock() {
    let fixture = Fixture::new();
    let bytes = b"same payload for both writers";
    let id = object_id(ObjectKind::Asset, bytes);
    let path = fixture.object(&id);
    let bucket = path.parent().unwrap();
    let (staged, wait_staged) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let wait_release = Mutex::new(wait_release);
    let failing = Store::from(
        fixture
            .fs
            .clone()
            .with_fault_injector(move |point| match point {
                FaultPoint::BeforeObjectHardLink => Err(io::ErrorKind::Unsupported.into()),
                FaultPoint::AfterObjectCopyBeforeSync => {
                    staged.send(()).unwrap();
                    wait_release
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(3))
                        .unwrap();
                    Err(io::Error::other("copy interrupted"))
                }
                _ => Ok(()),
            }),
    );
    let normal = fixture.store();
    let short = SessionControl {
        lock_timeout: Duration::ZERO,
        ..SessionControl::default()
    };
    thread::scope(|scope| {
        let copying = scope.spawn(|| {
            let control = SessionControl::default();
            let maint = failing.maint(false, &control).unwrap();
            maint.put_object(ObjectKind::Asset, bytes)
        });
        wait_staged.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read_dir(bucket).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let staged = fs::read_dir(bucket).unwrap().next().unwrap().unwrap();
            assert_eq!(staged.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        let maint = normal.maint(false, &short).unwrap();
        let competing = maint.put_object(ObjectKind::Asset, bytes);
        release.send(()).unwrap();
        assert_eq!(competing.unwrap_err().kind, SessionErrorKind::LockTimeout);
        assert_eq!(
            copying.join().unwrap().unwrap_err().kind,
            SessionErrorKind::Io
        );
    });
    assert!(!path.exists());
    assert_eq!(fs::read_dir(bucket).unwrap().count(), 0);

    let fallback = Store::from(fixture.fs.clone().with_fault_injector(|point| {
        if point == FaultPoint::BeforeObjectHardLink {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(())
    }));
    let maint = fallback.maint(false, &short).unwrap();
    assert_eq!(maint.put_object(ObjectKind::Asset, bytes).unwrap(), id);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(maint.put_object(ObjectKind::Asset, bytes).unwrap(), id);
    assert_eq!(fs::read_dir(bucket).unwrap().count(), 1);
}

#[test]
fn pin_rename_publishes_evictions_and_survives_post_publication_warning() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let (old, new) = {
        let store = fixture.store();
        let maint = store.maint(false, &control).unwrap();
        let guard = maint.commit(true, &control).unwrap();
        let generation = guard.read_head().unwrap().public.store_instance_id;
        let old = artifact(&maint, &generation, b"old pinned output");
        let new = artifact(&maint, &generation, b"new pinned output");
        assert_eq!(
            maint
                .pin(&generation, std::slice::from_ref(&old), 1)
                .unwrap(),
            None
        );
        (old, new)
    };
    let generation = &old.store_instance_id;
    for (fault, published) in [
        (FaultPoint::BeforePinIndexRename, false),
        (FaultPoint::AfterPinIndexRenameBeforeDirSync, true),
    ] {
        let failing = Store::from(fixture.fs.clone().with_fault_injector(move |point| {
            if point == fault {
                return Err(io::Error::other("pin publication interrupted"));
            }
            Ok(())
        }));
        let maint = failing.maint(false, &control).unwrap();
        let guard = maint.commit(true, &control).unwrap();
        let result = maint.pin(generation, std::slice::from_ref(&new), 1);
        drop(guard);
        drop(maint);
        let reopened = Store::from(FsStore::open(&fixture.root).unwrap());
        let maint = reopened.maint(false, &control).unwrap();
        let _guard = maint.commit(false, &control).unwrap();
        let visible = maint.pins(generation).unwrap();
        if published {
            assert!(result.unwrap().unwrap().contains("pin index was published"));
            assert_eq!(visible.as_slice(), std::slice::from_ref(&new));
        } else {
            assert_eq!(result.unwrap_err().kind, SessionErrorKind::Io);
            assert_eq!(visible.as_slice(), std::slice::from_ref(&old));
        }
    }
    assert!(fixture.object(&old.object_id).exists());
    let report = Session::new(fixture.store())
        .recover(false, &control)
        .unwrap();
    assert_eq!(report.swept.unwrap().removed_objects, 1);
    assert!(!fixture.object(&old.object_id).exists());
    assert!(fixture.object(&new.object_id).exists());
}

fn read_head(fixture: &Fixture) -> HeadManifest {
    serde_json::from_slice(&fs::read(fixture.root.join("HEAD")).unwrap()).unwrap()
}

fn point_at_index(fixture: &Fixture, object: Option<String>) {
    let control = SessionControl::default();
    let store = fixture.store();
    let maint = store.maint(false, &control).unwrap();
    let guard = maint.commit(true, &control).unwrap();
    let mut head = guard.read_head().unwrap();
    head.receipt_index_object = object;
    guard.write_head(&head).unwrap();
}

fn checkpoint(name: &str) -> SessionRequest {
    SessionRequest::History(HistoryRequest::CheckpointCreate {
        request_id: name.to_owned(),
        expected_head: ExpectedHead::ForceLatest,
        name: name.to_owned(),
        note: None,
        overwrite: false,
    })
}

#[test]
fn legacy_receipt_index_needs_current_tip_evidence_and_bound_index_checks_both_fields() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let session = Session::new(store.clone());
    let first = session.execute(checkpoint("first"), &control).unwrap();
    let bound = read_head(&fixture).receipt_index_object.unwrap();
    let mut index: Value = store
        .maint(false, &control)
        .unwrap()
        .read_json(ObjectKind::ReceiptIndex, &bound)
        .unwrap();
    index.as_object_mut().unwrap().remove("binding").unwrap();
    let legacy = store
        .maint(false, &control)
        .unwrap()
        .put_json(ObjectKind::ReceiptIndex, &index)
        .unwrap();

    point_at_index(&fixture, Some(legacy.clone()));
    let reopened = Session::new(FsStore::open(&fixture.root).unwrap());
    let replay = reopened.execute(checkpoint("first"), &control).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.head, first.head);

    let second = reopened.execute(checkpoint("second"), &control).unwrap();
    assert!(second.committed);
    let current = read_head(&fixture).receipt_index_object.unwrap();
    let maint = store.maint(false, &control).unwrap();
    let mut index: Value = maint.read_json(ObjectKind::ReceiptIndex, &current).unwrap();
    index["binding"]["commit_id"] = Value::String(first.head.head_commit.unwrap());
    let wrong_commit = maint.put_json(ObjectKind::ReceiptIndex, &index).unwrap();
    drop(maint);

    for stale in [None, Some(legacy), Some(bound), Some(wrong_commit)] {
        point_at_index(&fixture, stale);
        assert_eq!(
            FsStore::open_read_only(&fixture.root).unwrap_err().kind,
            SessionErrorKind::StoreCorrupted
        );
        assert_eq!(
            session.recover(false, &control).unwrap_err().kind,
            SessionErrorKind::StoreCorrupted
        );
        assert_eq!(
            session
                .execute(checkpoint("second"), &control)
                .unwrap_err()
                .kind,
            SessionErrorKind::StoreCorrupted
        );
    }
    point_at_index(&fixture, Some(current));
    assert!(FsStore::open(&fixture.root).is_ok());
}

#[test]
fn recreate_publishes_an_explicit_empty_index_bound_to_the_new_tip() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let session = Session::new(store.clone());
    let before = session.execute(checkpoint("first"), &control).unwrap().head;
    let after = session.recover(true, &control).unwrap().head;
    assert_ne!(after.store_instance_id, before.store_instance_id);
    assert_ne!(after.head_commit, before.head_commit);
    assert_eq!(after.commit_seq, before.commit_seq);
    let id = read_head(&fixture).receipt_index_object.unwrap();
    let index: Value = store
        .maint(false, &control)
        .unwrap()
        .read_json(ObjectKind::ReceiptIndex, &id)
        .unwrap();
    assert_eq!(index["store_instance_id"], after.store_instance_id);
    assert_eq!(index["binding"]["commit_seq"], after.commit_seq);
    assert_eq!(index["binding"]["commit_id"], after.head_commit.unwrap());
    assert!(index["entries"].as_object().unwrap().is_empty());
    assert!(FsStore::open(&fixture.root).is_ok());
}

#[test]
fn known_length_precedes_asset_allocation_and_open_bounds_structured_objects() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let mut record = commit_record(&store.head(&control).unwrap());
    record.action = CommitAction::Edit;
    let asset = b"small asset";
    let maint = store.maint(false, &control).unwrap();
    let id = maint.put_object(ObjectKind::Asset, asset).unwrap();
    let recipe = r#"{"schema_version":1,"defs":{},"roots":[]}"#;
    let revision = json!({
        "recipe_canonical_json": recipe,
        "recipe_digest": sha256_hex(recipe.as_bytes()),
        "template_source_json": null,
        "param_overrides": {},
        "resolved_params": {},
        "asset_lock": {"assets": {"model.obj": {
            "format_id": "obj",
            "content_digest": sha256_hex(asset),
            "files": {"model.obj": {
                "status": "present",
                "object_id": id,
                "byte_len": asset.len(),
                "sha256": sha256_hex(asset)
            }}
        }}},
        "import_policy": {},
        "model_kernel_version": "test",
        "csg_enabled": false,
        "compile_profile": {}
    });
    record.recipe_rev = Some(maint.put_json(ObjectKind::RecipeRev, &revision).unwrap());
    assert_eq!(
        maint
            .get_object_sized(ObjectKind::Asset, &id, asset.len() as u64, &control)
            .unwrap()
            .as_ref(),
        asset
    );
    drop(maint);
    publish_record(&store, &record).unwrap();
    assert!(FsStore::open(&fixture.root).is_ok());

    File::options()
        .write(true)
        .open(fixture.object(&id))
        .unwrap()
        .set_len(70 * 1024 * 1024)
        .unwrap();
    let maint = store.maint(false, &control).unwrap();
    assert_eq!(
        maint
            .get_object_sized(ObjectKind::Asset, &id, asset.len() as u64, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
    drop(maint);
    assert_eq!(
        FsStore::open(&fixture.root).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
    assert_eq!(
        Session::new(store.clone())
            .recover(false, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
    fs::write(fixture.object(&id), asset).unwrap();

    let commit_id = store.head(&control).unwrap().head_commit.unwrap();
    File::options()
        .write(true)
        .open(fixture.object(&commit_id))
        .unwrap()
        .set_len(70 * 1024 * 1024)
        .unwrap();
    assert_eq!(
        FsStore::open(&fixture.root).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
}

struct CancelAfterWrite {
    token: CancellationToken,
    bytes: usize,
}

impl Write for CancelAfterWrite {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes += bytes.len();
        self.token.cancel();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn artifact_copy_checks_both_digests_and_polls_cancellation_between_blocks() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let maint = store.maint(false, &control).unwrap();
    let bytes = vec![17; 128 * 1024];
    let id = maint.put_object(ObjectKind::Artifact, &bytes).unwrap();
    let len = bytes.len() as u64;
    let sha = sha256_hex(&bytes);
    let mut output = Vec::new();
    assert_eq!(
        maint
            .copy_artifact(&id, len, &"b".repeat(64), &mut output, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
    output.clear();
    maint
        .copy_artifact(&id, len, &sha, &mut output, &control)
        .unwrap();
    assert_eq!(output, bytes);

    let mut writer = CancelAfterWrite {
        token: control.cancellation.clone(),
        bytes: 0,
    };
    assert_eq!(
        maint
            .copy_artifact(&id, len, &sha, &mut writer, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::Cancelled
    );
    assert!((1..bytes.len()).contains(&writer.bytes));
}

#[test]
fn default_recovery_and_gc_cancel_after_acquiring_both_locks() {
    for recover in [false, true] {
        let fixture = Fixture::new();
        let control = SessionControl::default();
        let store = fixture.store();
        let id = store
            .maint(false, &control)
            .unwrap()
            .put_object(ObjectKind::Asset, b"abandoned asset")
            .unwrap();
        let token = control.cancellation.clone();
        let faulting = fixture.fs.clone().with_fault_injector(move |point| {
            if point == FaultPoint::BeforeSweep {
                token.cancel();
            }
            Ok(())
        });
        let session = Session::new(faulting);
        let error = if recover {
            session.recover(false, &control).unwrap_err()
        } else {
            session.gc(&control).unwrap_err()
        };
        assert_eq!(error.kind, SessionErrorKind::Cancelled);
        assert!(fixture.object(&id).exists());
        assert!(store.head(&SessionControl::default()).is_ok());
    }
}

#[test]
fn both_open_modes_use_the_supplied_control() {
    let fixture = Fixture::new();
    let control = SessionControl {
        lock_timeout: Duration::ZERO,
        ..SessionControl::default()
    };
    let lock = lock_file(&fixture.root, "MAINT.lock");
    lock.try_lock().unwrap();
    assert_eq!(
        FsStore::open_with_control(&fixture.root, false, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::LockTimeout
    );
    assert_eq!(
        FsStore::open_with_control(&fixture.root, true, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::LockTimeout
    );
    control.cancellation.cancel();
    assert_eq!(
        FsStore::open_with_control(&fixture.root, false, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::Cancelled
    );
    assert_eq!(
        FsStore::open_with_control(&fixture.root, true, &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::Cancelled
    );
}
