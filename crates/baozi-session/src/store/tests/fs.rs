use std::collections::BTreeSet;
use std::fs::{self, File, FileTimes, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

use crate::history::{CommitAction, CommitRecord, HeadManifest, ReceiptIndex, reachable};
use crate::{SessionError, SessionHead};

use super::super::{FaultPoint, FsStore};
use super::{ObjectKind, SessionControl, SessionErrorKind, Store, artifact, object_id, sha256_hex};

mod durability;

struct Fixture {
    _tmp: TempDir,
    root: PathBuf,
    fs: FsStore,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("session");
        let fs = FsStore::init_with_instance_id(&root, "a".repeat(64)).unwrap();
        Self {
            _tmp: tmp,
            root,
            fs,
        }
    }

    fn store(&self) -> Store {
        Store::from(self.fs.clone())
    }

    fn object(&self, id: &str) -> PathBuf {
        self.root.join("objects").join(&id[..2]).join(id)
    }
}

fn commit_record(head: &SessionHead) -> CommitRecord {
    CommitRecord {
        store_instance_id: head.store_instance_id.clone(),
        commit_seq: head.commit_seq + 1,
        parent_commit: head.head_commit.clone(),
        undo_target: None,
        recipe_rev: None,
        action: CommitAction::CheckpointCreate,
        artifacts: Vec::new(),
        build_key: None,
        message: None,
        audit: None,
    }
}

fn publish_record(store: &Store, record: &CommitRecord) -> Result<Option<String>, SessionError> {
    let control = SessionControl::default();
    let maint = store.maint(false, &control)?;
    let commit = maint.commit(true, &control)?;
    let mut head = commit.read_head()?;
    let mut index = ReceiptIndex::load(&maint, &head)?;
    head.public.head_commit = Some(maint.put_json(ObjectKind::Commit, record)?);
    head.public.commit_seq = record.commit_seq;
    head.public.recipe_rev.clone_from(&record.recipe_rev);
    index.bind(&head.public);
    head.receipt_index_object = Some(maint.put_json(ObjectKind::ReceiptIndex, &index)?);
    commit.write_head(&head)
}

fn assert_fault(point: FaultPoint, published: bool, bucket_created: bool, object_installed: bool) {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let previous = fixture.fs.head(&control).unwrap();
    let record = commit_record(&previous);
    let id = object_id(ObjectKind::Commit, &serde_json::to_vec(&record).unwrap());
    let store = fixture.fs.clone().with_fault_injector(move |current| {
        if current == point {
            Err(io::Error::other("injected interruption"))
        } else {
            Ok(())
        }
    });

    let result = publish_record(&store.into(), &record);
    if published {
        assert!(result.unwrap().unwrap().contains(&format!("{point:?}")));
    } else {
        let error = result.unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::Io);
        assert!(error.message.contains(&format!("{point:?}")));
    }

    let reopened = FsStore::open_read_only(&fixture.root).unwrap();
    let visible = reopened.head(&control).unwrap();
    let mut expected = previous;
    if published {
        expected.commit_seq = 1;
        expected.head_commit = Some(id.clone());
    }
    assert_eq!(visible, expected);
    let object = fixture.object(&id);
    assert_eq!(object.parent().unwrap().exists(), bucket_created);
    assert_eq!(object.exists(), object_installed);
    assert_eq!(fs::read_dir(fixture.root.join("tmp")).unwrap().count(), 0);
    assert!(!fs::read_dir(&fixture.root).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".HEAD.")
    }));
}

#[test]
fn after_object_write_before_sync_retains_previous_head() {
    assert_fault(FaultPoint::AfterObjectWriteBeforeSync, false, false, false);
}

#[test]
fn after_bucket_create_before_parent_sync_retains_previous_head() {
    assert_fault(
        FaultPoint::AfterBucketCreateBeforeParentSync,
        false,
        true,
        false,
    );
}

#[test]
fn after_object_sync_before_head_tmp_leaves_an_unpublished_object() {
    assert_fault(FaultPoint::AfterObjectSyncBeforeHeadTmp, false, true, true);
}

#[test]
fn after_head_tmp_write_before_head_sync_retains_previous_head() {
    assert_fault(
        FaultPoint::AfterHeadTmpWriteBeforeHeadSync,
        false,
        true,
        true,
    );
}

#[test]
fn after_head_sync_before_rename_retains_previous_head() {
    assert_fault(FaultPoint::AfterHeadSyncBeforeRename, false, true, true);
}

#[test]
fn after_head_rename_before_dir_sync_warns_with_new_head_visible() {
    assert_fault(FaultPoint::AfterHeadRenameBeforeDirSync, true, true, true);
}

#[test]
fn after_head_commit_before_return_warns_with_new_head_visible() {
    assert_fault(FaultPoint::AfterHeadCommitBeforeReturn, true, true, true);
}

#[test]
fn open_rejects_missing_permanent_files_without_recreating_them() {
    for name in ["FORMAT", "MAINT.lock", "COMMIT.lock", "HEAD"] {
        let fixture = Fixture::new();
        let path = fixture.root.join(name);
        fs::remove_file(&path).unwrap();
        assert_eq!(
            FsStore::open(&fixture.root).unwrap_err().kind,
            SessionErrorKind::StoreCorrupted,
            "{name}"
        );
        assert_eq!(
            FsStore::open_read_only(&fixture.root).unwrap_err().kind,
            SessionErrorKind::StoreCorrupted,
            "{name}"
        );
        assert!(!path.exists(), "{name}");
    }
}

#[test]
fn open_rejects_bad_format_and_inconsistent_head() {
    let fixture = Fixture::new();
    let format = fixture.root.join("FORMAT");
    assert_eq!(fs::read(&format).unwrap(), b"baozi-session-v1\n");
    fs::write(&format, b"baozi-session-v2\n").unwrap();
    assert_eq!(
        FsStore::open(&fixture.root).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
    fs::write(&format, b"baozi-session-v1\n").unwrap();

    let control = SessionControl::default();
    let store = fixture.store();
    let maint = store.maint(false, &control).unwrap();
    let commit = maint.commit(true, &control).unwrap();
    let mut head = commit.read_head().unwrap();
    head.public.commit_seq = 1;
    commit.write_head(&head).unwrap();
    drop(commit);
    drop(maint);
    assert_eq!(
        FsStore::open_read_only(&fixture.root).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
}

#[test]
fn both_open_modes_verify_all_head_reachable_objects() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let mut record = commit_record(&store.head(&control).unwrap());
    let maint = store.maint(false, &control).unwrap();
    let artifact = artifact(&maint, &record.store_instance_id, b"reachable output");
    record.artifacts.push(artifact.clone());
    drop(maint);
    assert_eq!(publish_record(&store, &record).unwrap(), None);
    assert!(FsStore::open(&fixture.root).is_ok());
    assert!(FsStore::open_read_only(&fixture.root).is_ok());

    fs::write(fixture.object(&artifact.object_id), b"truncated").unwrap();
    assert_eq!(
        FsStore::open(&fixture.root).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
    assert_eq!(
        FsStore::open_read_only(&fixture.root).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
}

#[test]
fn object_install_reuses_valid_data_and_refuses_to_clobber_corruption() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let maint = store.maint(false, &control).unwrap();
    let id = maint.put_object(ObjectKind::Asset, b"good").unwrap();
    assert_eq!(maint.put_object(ObjectKind::Asset, b"good").unwrap(), id);
    assert_eq!(
        maint.get_object(ObjectKind::Asset, &id).unwrap().as_ref(),
        b"good"
    );
    for invalid_id in [id.to_uppercase().as_str(), "../../HEAD", &"é".repeat(32)] {
        assert_eq!(
            maint
                .get_object(ObjectKind::Asset, invalid_id)
                .unwrap_err()
                .kind,
            SessionErrorKind::StoreCorrupted
        );
    }
    assert_eq!(
        maint
            .get_object(ObjectKind::Artifact, &id)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );

    for corrupt in [b"bad!".as_slice(), b"bad".as_slice()] {
        fs::write(fixture.object(&id), corrupt).unwrap();
        assert_eq!(
            maint.get_object(ObjectKind::Asset, &id).unwrap_err().kind,
            SessionErrorKind::StoreCorrupted
        );
        assert_eq!(
            maint
                .put_object(ObjectKind::Asset, b"good")
                .unwrap_err()
                .kind,
            SessionErrorKind::StoreCorrupted
        );
        assert_eq!(fs::read(fixture.object(&id)).unwrap(), corrupt);
    }
}

#[test]
fn artifact_chunks_verify_bytes_outside_the_requested_range() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let maint = store.maint(false, &control).unwrap();
    let mut bytes: Vec<_> = (0_u8..=250).cycle().take(70_000).collect();
    let id = maint.put_object(ObjectKind::Artifact, &bytes).unwrap();
    let raw = sha256_hex(&bytes);
    let length = bytes.len() as u64;
    assert_eq!(
        maint.artifact_chunk(&id, length, &raw, 32_750, 80).unwrap(),
        bytes[32_750..32_830]
    );
    assert_eq!(
        maint
            .artifact_chunk(&id, length, &raw, length - 2, 64)
            .unwrap(),
        bytes[69_998..]
    );
    assert!(
        maint
            .artifact_chunk(&id, length, &raw, length, 3)
            .unwrap()
            .is_empty()
    );
    assert!(
        maint
            .artifact_chunk(&id, length, &raw, 0, 0)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        maint
            .artifact_chunk(&id, length, &"0".repeat(64), 0, 1)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
    assert_eq!(
        maint
            .artifact_chunk(&id, length - 1, &raw, 0, 1)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
    bytes[69_999] ^= 1;
    fs::write(fixture.object(&id), bytes).unwrap();
    assert_eq!(
        maint
            .artifact_chunk(&id, length, &raw, 0, 1)
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
}

#[test]
fn persistent_pins_use_sequence_order_and_sweep_retains_their_objects() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let generation = store.head(&control).unwrap().store_instance_id;
    let maint = store.maint(false, &control).unwrap();
    let commit = maint.commit(true, &control).unwrap();
    let first = artifact(&maint, &generation, b"first");
    let second = artifact(&maint, &generation, b"second");
    // Give the earliest legacy pin the newest mtime, then reopen before inserting a third pin.
    for (sequence, artifact, time) in [(1, &first, 100), (2, &second, 10)] {
        let path = fixture
            .root
            .join("pins")
            .join(format!("{}.json", artifact.artifact_id));
        let record = serde_json::json!({ "sequence": sequence, "artifact": artifact });
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(
                FileTimes::new().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(time)),
            )
            .unwrap();
    }
    drop(commit);
    drop(maint);

    let store = Store::from(FsStore::open(&fixture.root).unwrap());
    let maint = store.maint(true, &control).unwrap();
    let _commit = maint.commit(true, &control).unwrap();
    let third = artifact(&maint, &generation, b"third");
    maint
        .pin(&generation, std::slice::from_ref(&third), 2)
        .unwrap();
    assert_eq!(
        maint.pins(&generation).unwrap(),
        [second.clone(), third.clone()]
    );
    let fourth = artifact(&maint, &generation, b"fourth");
    maint
        .pin(&generation, &[second.clone(), fourth.clone()], 2)
        .unwrap();
    assert_eq!(
        maint.pins(&generation).unwrap(),
        [second.clone(), fourth.clone()]
    );
    fs::write(fixture.root.join("tmp/.object.1.2.tmp"), b"orphan temp").unwrap();
    fs::write(fixture.root.join(".HEAD.1.2.tmp"), b"unpublished head").unwrap();
    fs::write(
        fixture.root.join("pins/.INDEX.1.2.tmp"),
        b"unpublished pin index",
    )
    .unwrap();
    fs::write(
        fixture
            .object(&fourth.object_id)
            .with_file_name(".object.1.2.tmp"),
        b"abandoned same-bucket copy",
    )
    .unwrap();
    let report = maint
        .sweep(&generation, &BTreeSet::new(), false, &control)
        .unwrap();
    assert_eq!(report.removed_objects, 2);
    assert_eq!(report.removed_pins, 0);
    assert_eq!(report.removed_temps, 4);
    assert!(!fixture.object(&first.object_id).exists());
    assert!(fixture.object(&second.object_id).exists());
    assert!(!fixture.object(&third.object_id).exists());
    assert!(fixture.object(&fourth.object_id).exists());
    assert_eq!(fs::read_dir(fixture.root.join("pins")).unwrap().count(), 1);

    let cleared = maint
        .sweep(
            &generation,
            &BTreeSet::from([fourth.object_id.clone()]),
            true,
            &control,
        )
        .unwrap();
    assert_eq!(cleared.removed_objects, 1);
    assert_eq!(cleared.removed_pins, 2);
    assert!(fixture.object(&fourth.object_id).exists());
    assert!(fixture.root.join("MAINT.lock").is_file());
    assert!(fixture.root.join("COMMIT.lock").is_file());
}

#[test]
fn sweep_after_a_publication_warning_discards_stale_pins_and_objects() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = fixture.store();
    let record = commit_record(&store.head(&control).unwrap());
    publish_record(&store, &record).unwrap();
    let previous = store.head(&control).unwrap().head_commit.unwrap();
    let failing = Store::from(fixture.fs.clone().with_fault_injector(|point| {
        if point == FaultPoint::AfterHeadRenameBeforeDirSync {
            Err(io::Error::other("sync skipped"))
        } else {
            Ok(())
        }
    }));
    let maint = failing.maint(true, &control).unwrap();
    let commit = maint.commit(true, &control).unwrap();
    let stale = artifact(&maint, &record.store_instance_id, b"stale pin");
    maint
        .pin(&record.store_instance_id, std::slice::from_ref(&stale), 1)
        .unwrap();
    let replacement = HeadManifest::genesis("b".repeat(64));
    assert!(commit.write_head(&replacement).unwrap().is_some());
    assert!(fixture.object(&previous).exists());
    assert!(fixture.object(&stale.object_id).exists());
    drop(commit);
    drop(maint);

    let reopened = Store::from(FsStore::open(&fixture.root).unwrap());
    let maint = reopened.maint(true, &control).unwrap();
    let commit = maint.commit(true, &control).unwrap();
    let visible = commit.read_head().unwrap();
    let generation = &visible.public.store_instance_id;
    assert!(maint.pins(generation).unwrap().is_empty());
    let live = artifact(&maint, generation, b"current pin");
    maint
        .pin(generation, std::slice::from_ref(&live), 1)
        .unwrap();
    assert_eq!(
        maint.pins(generation).unwrap().as_slice(),
        std::slice::from_ref(&live)
    );
    let marked = reachable(&maint, &visible, &control).unwrap();
    let report = maint.sweep(generation, &marked, false, &control).unwrap();
    assert_eq!(report.removed_objects, 3);
    assert_eq!(report.removed_pins, 1);
    assert!(fixture.object(&live.object_id).exists());
    assert!(!fixture.object(&previous).exists());
    assert!(!fixture.object(&stale.object_id).exists());
    drop(commit);
    drop(maint);
    assert_eq!(
        FsStore::open(&fixture.root)
            .unwrap()
            .head(&control)
            .unwrap(),
        replacement.public
    );
}

#[cfg(unix)]
#[test]
fn sweep_deletes_nothing_if_the_root_sync_fails() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    let store = fixture.store();
    let control = SessionControl::default();
    let maint = store.maint(true, &control).unwrap();
    let commit = maint.commit(true, &control).unwrap();
    let generation = commit.read_head().unwrap().public.store_instance_id;
    let pinned = artifact(&maint, &generation, b"pin to clear");
    maint
        .pin(&generation, std::slice::from_ref(&pinned), 1)
        .unwrap();
    let pin_file = fixture.root.join("pins/INDEX");
    let temp_file = fixture.root.join("tmp/.object.1.2.tmp");
    fs::write(&temp_file, b"temp to sweep").unwrap();

    let original = fs::metadata(&fixture.root).unwrap().permissions();
    fs::set_permissions(&fixture.root, fs::Permissions::from_mode(0o300)).unwrap();
    let attempt = File::open(&fixture.root).err().map(|error| {
        (
            error,
            maint.sweep(&generation, &BTreeSet::new(), true, &control),
        )
    });
    fs::set_permissions(&fixture.root, original).unwrap();
    if let Some((error, report)) = attempt {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(report.unwrap_err().kind, SessionErrorKind::Io);
        assert!(pin_file.exists());
        assert!(fixture.object(&pinned.object_id).exists());
        assert!(temp_file.exists());
    }
}

fn lock_file(root: &Path, name: &str) -> File {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(name))
        .unwrap()
}

#[test]
fn shared_commit_guards_use_independent_file_handles() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let control = SessionControl::default();
    let (ready, wait_ready) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    thread::scope(|scope| {
        let maint = store.maint(false, &control).unwrap();
        let commit = maint.commit(false, &control).unwrap();
        let lock = lock_file(&fixture.root, "COMMIT.lock");
        let store = &store;
        let control = &control;
        let reader = scope.spawn(move || {
            let maint = store.maint(false, control).unwrap();
            let guard = maint.commit(false, control).unwrap();
            ready.send(()).unwrap();
            wait_release.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(guard.read_head().unwrap().public.commit_seq, 0);
        });
        wait_ready.recv().unwrap();
        drop(commit);
        drop(maint);
        let attempt = lock.try_lock();
        release.send(()).unwrap();
        reader.join().unwrap();
        assert!(matches!(attempt, Err(TryLockError::WouldBlock)));
        lock.try_lock().unwrap();
    });
}

#[test]
fn lock_contention_times_out_and_waits_can_be_cancelled() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let control = SessionControl::default();
    let maint = store.maint(true, &control).unwrap();
    thread::scope(|scope| {
        let store = &store;
        let short = SessionControl {
            lock_timeout: Duration::from_millis(10),
            ..SessionControl::default()
        };
        let timeout = scope
            .spawn(move || store.head(&short))
            .join()
            .unwrap()
            .unwrap_err();
        assert_eq!(timeout.kind, SessionErrorKind::LockTimeout);

        let pending = SessionControl::default();
        let token = pending.cancellation.clone();
        let (started, wait_started) = mpsc::channel();
        let waiting = scope.spawn(move || {
            started.send(()).unwrap();
            store.head(&pending)
        });
        wait_started.recv().unwrap();
        token.cancel();
        assert_eq!(
            waiting.join().unwrap().unwrap_err().kind,
            SessionErrorKind::Cancelled
        );
    });
    drop(maint);
    assert_eq!(store.head(&control).unwrap().commit_seq, 0);
}

#[test]
fn read_only_handles_disallow_storage_writes_even_with_writable_control() {
    let fixture = Fixture::new();
    let control = SessionControl::default();
    let store = Store::from(FsStore::open_read_only(&fixture.root).unwrap());
    assert!(store.is_read_only());
    assert_eq!(
        store.maint(true, &control).err().unwrap().kind,
        SessionErrorKind::ReadOnly
    );
    let maint = store.maint(false, &control).unwrap();
    assert_eq!(
        maint.commit(true, &control).err().unwrap().kind,
        SessionErrorKind::ReadOnly
    );
    assert_eq!(
        maint
            .put_object(ObjectKind::Asset, b"blocked")
            .unwrap_err()
            .kind,
        SessionErrorKind::ReadOnly
    );
    let guard = maint.commit(false, &control).unwrap();
    assert_eq!(guard.read_head().unwrap().public.commit_seq, 0);
    assert_eq!(fs::read_dir(fixture.root.join("tmp")).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn shared_lock_acquisition_needs_only_read_permission() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    for name in ["MAINT.lock", "COMMIT.lock"] {
        fs::set_permissions(fixture.root.join(name), fs::Permissions::from_mode(0o444)).unwrap();
    }
    let control = SessionControl {
        lock_timeout: Duration::ZERO,
        ..SessionControl::default()
    };
    let read_only = FsStore::open_read_only(&fixture.root).unwrap();
    assert_eq!(read_only.head(&control).unwrap().commit_seq, 0);
    let writable = fixture.store();
    let maint = writable.maint(false, &control).unwrap();
    let commit = maint.commit(false, &control).unwrap();
    assert_eq!(commit.read_head().unwrap().public.commit_seq, 0);
    drop(commit);
    if let Err(error) = File::options()
        .write(true)
        .open(fixture.root.join("COMMIT.lock"))
    {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(
            maint.commit(true, &control).err().unwrap().kind,
            SessionErrorKind::Io
        );
    }
    drop(maint);
    if let Err(error) = File::options()
        .write(true)
        .open(fixture.root.join("MAINT.lock"))
    {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(
            writable.maint(true, &control).err().unwrap().kind,
            SessionErrorKind::Io
        );
    }
}

#[cfg(unix)]
#[test]
fn refuses_symlink_roots_and_internal_files() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();
    let alias = fixture.root.with_file_name("alias");
    symlink(fixture.root.parent().unwrap(), &alias).unwrap();
    assert_eq!(
        FsStore::open(alias.join("session")).unwrap_err().kind,
        SessionErrorKind::PathExcluded
    );
    assert_eq!(
        FsStore::init(alias.join("new")).unwrap_err().kind,
        SessionErrorKind::PathExcluded
    );
    assert!(!fixture.root.with_file_name("new").exists());

    let store = fixture.store();
    let control = SessionControl::default();
    let maint = store.maint(false, &control).unwrap();
    let id = maint.put_object(ObjectKind::Asset, b"data").unwrap();
    let outside = fixture.root.with_file_name("outside");
    let object = fixture.object(&id);
    fs::rename(&object, &outside).unwrap();
    symlink(&outside, &object).unwrap();
    assert_eq!(
        maint.get_object(ObjectKind::Asset, &id).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
    assert_eq!(
        maint
            .put_object(ObjectKind::Asset, b"data")
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreCorrupted
    );
    assert_eq!(fs::read(&outside).unwrap(), b"data");
    drop(maint);

    let lock = fixture.root.join("COMMIT.lock");
    let outside_lock = fixture.root.with_file_name("outside.lock");
    fs::rename(&lock, &outside_lock).unwrap();
    symlink(&outside_lock, &lock).unwrap();
    assert_eq!(
        FsStore::open_read_only(&fixture.root).unwrap_err().kind,
        SessionErrorKind::StoreCorrupted
    );
}
