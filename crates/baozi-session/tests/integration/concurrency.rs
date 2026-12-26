use std::{
    cell::Cell,
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use baozi_core::Scene;
use baozi_eval::ContactMatingExemption;
use baozi_session::*;

#[allow(dead_code)]
#[path = "../support/session.rs"]
mod support;
use support::{apply, edit};

const WRITERS: usize = 8;

struct BarrierHost {
    arrived: AtomicUsize,
    participants: usize,
    barrier: Barrier,
}

impl SessionHost for BarrierHost {
    fn condition_scene(
        &self,
        _scene: &mut Scene,
        _delivery: &DeliverySpec,
        _mating: &mut Vec<ContactMatingExemption>,
        _control: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        if self.arrived.fetch_add(1, Ordering::AcqRel) < self.participants {
            self.barrier.wait();
        }
        Ok(HostDiagnostics::default())
    }
}

fn run_race(store: Store, exact: bool) {
    let session = Session::new(store).with_host(BarrierHost {
        arrived: AtomicUsize::new(0),
        participants: WRITERS,
        barrier: Barrier::new(WRITERS),
    });
    let head = session.head(&SessionControl::default()).unwrap();
    let contested: Vec<_> = (0..WRITERS)
        .map(|ordinal| {
            let session = session.clone();
            let name = format!("writer-{ordinal}");
            let expected = if exact {
                head.expected()
            } else {
                ExpectedHead::ForceLatest
            };
            std::thread::spawn(move || {
                let request = edit(&name, expected, &name);
                let result = session.execute(request.clone(), &SessionControl::default());
                (request, result)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    let wins = contested
        .iter()
        .filter(|(_, result)| result.as_ref().is_ok_and(|receipt| receipt.committed))
        .count();
    assert_eq!(wins, 1);
    assert_eq!(
        session.head(&SessionControl::default()).unwrap().commit_seq,
        1
    );
    for (request, result) in contested {
        if let Err(error) = result {
            assert_eq!(error.kind, SessionErrorKind::HeadConflict);
            if !exact {
                let next = session
                    .execute(request, &SessionControl::default())
                    .unwrap();
                assert!(next.committed && !next.replayed);
            }
        }
    }
    assert_eq!(
        session.head(&SessionControl::default()).unwrap().commit_seq,
        if exact { 1 } else { WRITERS as u64 }
    );
    session.gc(&SessionControl::default()).unwrap();
}

#[test]
fn memory_exact_single_winner_and_force_latest_retry() {
    run_race(MemoryStore::new().into(), true);
    run_race(MemoryStore::new().into(), false);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn filesystem_exact_single_winner_and_force_latest_retry() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    run_race(FsStore::init(path.join("exact")).unwrap().into(), true);
    run_race(FsStore::init(path.join("force")).unwrap().into(), false);
}

#[test]
fn same_request_is_rechecked_before_commit_cas() {
    let session = Session::new(MemoryStore::new()).with_host(BarrierHost {
        arrived: AtomicUsize::new(0),
        participants: 2,
        barrier: Barrier::new(2),
    });
    let request = edit(
        "duplicate",
        session.head(&SessionControl::default()).unwrap().expected(),
        "same",
    );
    let other = session.clone();
    let retry = request.clone();
    let thread =
        std::thread::spawn(move || other.execute(retry, &SessionControl::default()).unwrap());
    let left = session
        .execute(request, &SessionControl::default())
        .unwrap();
    let right = thread.join().unwrap();
    assert_eq!(left.head, right.head);
    assert_ne!(left.replayed, right.replayed);
    assert!(left.committed && right.committed);
}

#[test]
fn resolved_force_latest_retry_replays_the_winning_baseline_policy() {
    struct FormatHost;
    impl SessionHost for FormatHost {
        fn supports_import_format(&self, id: &str) -> bool {
            matches!(id, "obj" | "ply")
        }
    }

    let session = Session::new(MemoryStore::new()).with_host(FormatHost);
    let control = SessionControl::default();
    apply(&session, "base", "base");
    let change_policy = |format: &str| {
        let mut request = EditRequest::new(
            format,
            ExpectedHead::ForceLatest,
            vec![EditOp::SetName {
                name: Some(format.into()),
            }],
        );
        request.import_policy = Some({
            let mut import_policy_record = ImportPolicyRecord::default();
            import_policy_record.required_formats = vec![format.into()];
            import_policy_record
        });
        let receipt = session
            .execute(SessionRequest::Edit(request), &control)
            .unwrap();
        assert!(receipt.committed);
        receipt.head
    };
    change_policy("obj");

    let resolve = |revision: Option<&RecipeRevision>| {
        let mut policy = revision.unwrap().import_policy.clone();
        policy.strict = true;
        Ok(BaselineEditPlan::new(
            vec![EditOp::SetName {
                name: Some("same edit".into()),
            }],
            Some(policy),
        ))
    };
    let request = EditRequest::new("duplicate", ExpectedHead::ForceLatest, Vec::new());
    let (arrived_send, arrived_receive) = mpsc::channel();
    let (resume_send, resume_receive) = mpsc::channel();
    let retry = {
        let session = session.clone();
        let request = request.clone();
        std::thread::spawn(move || {
            let first = Cell::new(true);
            session.execute_edit_with_baseline_plan(
                request,
                &SessionControl::default(),
                false,
                |revision| {
                    if first.replace(false) {
                        assert_eq!(revision.unwrap().import_policy.required_formats, ["obj"]);
                        arrived_send.send(()).unwrap();
                        resume_receive.recv_timeout(Duration::from_secs(5)).unwrap();
                    } else {
                        assert_eq!(revision.unwrap().import_policy.required_formats, ["ply"]);
                    }
                    resolve(revision)
                },
            )
        })
    };
    arrived_receive
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    let winning_baseline = change_policy("ply");
    let winner = session
        .execute_edit_with_baseline_plan(request, &control, false, resolve)
        .unwrap();
    assert!(winner.committed && !winner.replayed);
    resume_send.send(()).unwrap();
    let replay = retry.join().unwrap().unwrap();
    assert!(replay.committed && replay.replayed);
    assert_eq!(replay.head, winner.head);
    assert_eq!(replay.baseline_head.as_ref(), Some(&winning_baseline));
}

struct PausedHost {
    entered: Arc<Barrier>,
    resume: Arc<Barrier>,
}

impl SessionHost for PausedHost {
    fn condition_scene(
        &self,
        _scene: &mut Scene,
        _delivery: &DeliverySpec,
        _mating: &mut Vec<ContactMatingExemption>,
        _control: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        self.entered.wait();
        self.resume.wait();
        Ok(HostDiagnostics::default())
    }
}

fn assert_gc_waits_for_reader(store: Store) {
    let initial = Session::new(store.clone());
    apply(&initial, "base", "base");
    let entered = Arc::new(Barrier::new(2));
    let resume = Arc::new(Barrier::new(2));
    let reader = Session::new(store).with_host(PausedHost {
        entered: Arc::clone(&entered),
        resume: Arc::clone(&resume),
    });
    let reader = std::thread::spawn(move || {
        reader.execute(
            SessionRequest::Query(QueryKind::Lint {
                revision: RevisionTarget::Head,
                delivery: DeliverySpec::default(),
                verify: VerifySpec::default(),
            }),
            &{
                let mut session_control = SessionControl::default();
                session_control.read_only = true;
                session_control
            },
        )
    });
    entered.wait();
    let mut quick = SessionControl::default();
    quick.lock_timeout = Duration::from_millis(25);
    let blocked_gc = initial.gc(&quick);
    let blocked_recover = initial.recover(false, &quick);
    // The reader holds maintenance, but the commit lock is free during its scene work.
    let result = initial.execute(
        edit("while-reading", ExpectedHead::ForceLatest, "writer"),
        &quick,
    );
    resume.wait();
    let snapshot = reader.join().unwrap().unwrap();
    assert!(result.unwrap().committed);
    assert_eq!(snapshot.head.commit_seq, 1);
    assert_eq!(blocked_gc.unwrap_err().kind, SessionErrorKind::LockTimeout);
    assert_eq!(
        blocked_recover.unwrap_err().kind,
        SessionErrorKind::LockTimeout
    );
    initial.gc(&quick).unwrap();
}

#[test]
fn memory_gc_and_recovery_wait_for_active_reader() {
    assert_gc_waits_for_reader(MemoryStore::new().into());
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn filesystem_gc_and_recovery_wait_for_read_only_reader() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    assert_gc_waits_for_reader(FsStore::init(path).unwrap().into());
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn gc_cannot_remove_an_active_writers_staged_objects() {
    use std::sync::atomic::AtomicBool;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let store = FsStore::init(&path).unwrap();
    let entered = Arc::new(Barrier::new(2));
    let resume = Arc::new(Barrier::new(2));
    let writer = {
        let entered = Arc::clone(&entered);
        let resume = Arc::clone(&resume);
        let first_object = AtomicBool::new(true);
        let store = store.clone().with_fault_injector(move |point| {
            if point == FaultPoint::AfterObjectWriteBeforeSync
                && first_object.swap(false, Ordering::AcqRel)
            {
                entered.wait();
                resume.wait();
            }
            Ok(())
        });
        std::thread::spawn(move || apply(&Session::new(store), "writer", "writer"))
    };
    let other = Session::new(store);
    entered.wait();
    let mut quick = SessionControl::default();
    quick.lock_timeout = Duration::from_millis(25);
    let head = other.head(&quick);
    let sweep = other.gc(&quick);
    let recover = other.recover(false, &quick);
    resume.wait();
    assert!(writer.join().unwrap().committed);
    assert_eq!(head.unwrap().commit_seq, 0);
    assert_eq!(sweep.unwrap_err().kind, SessionErrorKind::LockTimeout);
    assert_eq!(recover.unwrap_err().kind, SessionErrorKind::LockTimeout);
    other.gc(&quick).unwrap();
    assert_eq!(
        FsStore::open_read_only(&path)
            .unwrap()
            .head(&quick)
            .unwrap()
            .commit_seq,
        1
    );
}

#[test]
fn concurrent_winners_use_the_same_strict_intent_comparison() {
    for (left, right, equivalent) in [
        (r#""bzi 1\n""#, r#""bzi 1\u000a""#, true),
        (r#"{"schema_version":1}"#, r#""bzi 1\u000a""#, false),
    ] {
        let session = Session::new(MemoryStore::new()).with_host(BarrierHost {
            arrived: AtomicUsize::new(0),
            participants: 2,
            barrier: Barrier::new(2),
        });
        let run = |raw| {
            session.execute_json(&format!(r#"{{"tool":"edit","request_id":"same","expected_head":"force_latest","ops":[{{"op":"replace_recipe","recipe":{raw}}}]}}"#), &SessionControl::default())
        };
        let (a, b) = std::thread::scope(|scope| {
            let other = scope.spawn(|| run(left));
            (run(right), other.join().unwrap())
        });
        let candidates = [a, b];
        assert_eq!(
            candidates
                .iter()
                .filter(|r| r.as_ref().is_ok_and(|r| r.committed && !r.replayed))
                .count(),
            1
        );
        assert_eq!(
            session.head(&SessionControl::default()).unwrap().commit_seq,
            1
        );
        if equivalent {
            assert_eq!(
                candidates
                    .iter()
                    .filter(|r| r.as_ref().is_ok_and(|r| r.replayed))
                    .count(),
                1
            );
            assert!(run(left).unwrap().replayed && run(right).unwrap().replayed);
        } else {
            assert_eq!(
                candidates.into_iter().find_map(Result::err).unwrap().kind,
                SessionErrorKind::IdempotencyConflict
            );
        }
    }
}
