use std::fs::{self, File, TryLockError};
use std::io;
use std::sync::{Mutex, mpsc};
use std::thread;

use baozi::session::FaultPoint;

use super::*;

#[test]
fn maintenance_cancels_from_python_after_both_exclusive_locks() {
    Python::initialize();
    Python::attach(|py| {
        let module = PyModule::new(py, "maintenance_tests").unwrap();
        error::register(&module).unwrap();

        for operation in ["gc", "recover"] {
            let directory = py
                .import("tempfile")
                .unwrap()
                .call_method0("TemporaryDirectory")
                .unwrap();
            let path = directory
                .getattr("name")
                .unwrap()
                .extract::<PathBuf>()
                .unwrap();
            let store = FsStore::init(path.canonicalize().unwrap().join("session")).unwrap();
            let root = store.root().to_path_buf();
            let initial = store.head(&SessionControl::default()).unwrap();
            let orphan = root.join("tmp").join("abandoned");
            fs::write(&orphan, b"discard").unwrap();

            let (entered_tx, entered_rx) = mpsc::sync_channel(1);
            let (resume_tx, resume_rx) = mpsc::sync_channel(1);
            let resume_rx = Mutex::new(resume_rx);
            let faulting = store.clone().with_fault_injector(move |point| {
                if point == FaultPoint::BeforeSweep {
                    entered_tx.send(()).map_err(io::Error::other)?;
                    resume_rx
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(10))
                        .map_err(io::Error::other)?;
                }
                Ok(())
            });
            let session = Py::new(py, Session::new(faulting, false, None, None)).unwrap();
            let token = Py::new(py, CancellationToken(baozi::CancellationToken::new())).unwrap();
            let cancel = token.clone_ref(py);
            let worker = thread::spawn(move || {
                Python::attach(|py| {
                    let kwargs = PyDict::new(py);
                    kwargs.set_item("cancellation", token.bind(py))?;
                    session
                        .bind(py)
                        .call_method(operation, (), Some(&kwargs))
                        .map(Bound::unbind)
                })
            });

            let result = py.detach(move || {
                entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                // Probe both locks independently before requesting cancellation.
                // A shared lock must be blocked by the paused maintenance operation.
                for name in ["MAINT.lock", "COMMIT.lock"] {
                    let probe = File::open(root.join(name)).unwrap();
                    assert!(matches!(
                        probe.try_lock_shared(),
                        Err(TryLockError::WouldBlock)
                    ));
                }
                Python::attach(|py| {
                    cancel.bind(py).call_method0("cancel").unwrap();
                });
                resume_tx.send(()).unwrap();
                worker.join().unwrap()
            });
            let err = result.unwrap_err();
            assert!(err.is_instance_of::<error::BaoziCancelledError>(py));
            assert_eq!(
                err.value(py)
                    .getattr("code")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "session.cancelled"
            );
            assert!(orphan.exists());
            assert_eq!(
                store
                    .head(&SessionControl {
                        lock_timeout: Duration::ZERO,
                        ..SessionControl::default()
                    })
                    .unwrap(),
                initial
            );
            directory.call_method0("cleanup").unwrap();
        }
    });
}
