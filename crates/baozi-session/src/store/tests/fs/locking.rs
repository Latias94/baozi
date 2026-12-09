#[cfg(unix)]
use std::fs::File;
use std::fs::{self, TryLockError};
#[cfg(unix)]
use std::io;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::{Fixture, FsStore, ObjectKind, SessionControl, SessionErrorKind, Store, lock_file};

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
