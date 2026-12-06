use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use baozi::session::{
    CheckpointRecord, ExpectedHead, HistoryRequest, RevisionTarget, SessionError, SessionErrorKind,
    SessionHead, SessionRequest, UndoTarget,
};

use crate::cli::session::{CheckpointArgs, MutationArgs, RollbackArgs, UndoArgs};
use crate::commands::Outcome;

use super::{CliSession, Invocation, Reply, invalid};

type Result<T> = std::result::Result<T, SessionError>;

pub(super) fn intent(args: MutationArgs) -> (String, ExpectedHead) {
    let request_id = args.request_id.unwrap_or_else(|| {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nonce = RandomState::new().hash_one((
            SystemTime::now(),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        format!("cli-{nonce:016x}")
    });
    (
        request_id,
        args.expected_head.unwrap_or(ExpectedHead::ForceLatest),
    )
}

pub(super) fn revision(cli: &CliSession, selector: Option<&str>) -> Result<RevisionTarget> {
    match selector.unwrap_or("head") {
        "head" => Ok(RevisionTarget::Head),
        "genesis" => Ok(RevisionTarget::Genesis),
        selector if let Some(name) = selector.strip_prefix("checkpoint:") => {
            Ok(RevisionTarget::Checkpoint(name.into()))
        }
        selector
            if is_commit_id(selector) || selector.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            commit(cli, selector)
        }
        selector => Ok(RevisionTarget::Checkpoint(selector.into())),
    }
}

fn is_commit_id(selector: &str) -> bool {
    selector.len() == 64
        && selector
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

pub(super) fn commit(cli: &CliSession, selector: &str) -> Result<RevisionTarget> {
    if is_commit_id(selector) {
        return Ok(RevisionTarget::Commit(selector.into()));
    }
    let sequence = selector
        .parse::<u64>()
        .map_err(|_| invalid("expected a commit sequence or a 64-character lowercase commit ID"))?;
    if sequence == 0 {
        return Ok(RevisionTarget::Genesis);
    }
    let page = cli.execute(SessionRequest::History(HistoryRequest::Log {
        before: sequence.checked_add(1),
        limit: 1,
    }))?;
    let entry = &page.data["commits"][0];
    if entry["commit_seq"].as_u64() == Some(sequence)
        && let Some(id) = entry["commit_id"].as_str()
    {
        return Ok(RevisionTarget::Commit(id.into()));
    }
    Err(SessionError::new(
        SessionErrorKind::NotFound,
        format!("commit sequence {sequence} is not reachable"),
    ))
}

pub(super) fn pin(
    cli: &CliSession,
    target: RevisionTarget,
    head: &SessionHead,
) -> Result<RevisionTarget> {
    Ok(match target {
        RevisionTarget::Head => head
            .head_commit
            .clone()
            .map_or(RevisionTarget::Genesis, RevisionTarget::Commit),
        RevisionTarget::Checkpoint(name) => match checkpoint_record(cli, &name)?.target {
            UndoTarget::Genesis => RevisionTarget::Genesis,
            UndoTarget::Commit(id) => RevisionTarget::Commit(id),
        },
        target => target,
    })
}

pub(super) fn revision_sequence(
    cli: &CliSession,
    target: &RevisionTarget,
    head: &SessionHead,
) -> Result<u64> {
    match target {
        RevisionTarget::Head => Ok(head.commit_seq),
        RevisionTarget::Genesis => Ok(0),
        RevisionTarget::Checkpoint(name) => Ok(checkpoint_record(cli, name)?.commit_seq),
        RevisionTarget::Commit(id) => {
            let mut before = head.commit_seq.checked_add(1);
            loop {
                let receipt = cli.execute(SessionRequest::History(HistoryRequest::Log {
                    before,
                    limit: 1024,
                }))?;
                if let Some(seq) = receipt.data["commits"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|row| row["commit_id"].as_str() == Some(id))
                    .and_then(|row| row["commit_seq"].as_u64())
                {
                    return Ok(seq);
                }
                before = receipt.data["next_before"].as_u64();
                if before.is_none() {
                    return Err(SessionError::new(
                        SessionErrorKind::NotFound,
                        "commit is not reachable from HEAD",
                    ));
                }
            }
        }
    }
}

fn checkpoint_record(cli: &CliSession, name: &str) -> Result<CheckpointRecord> {
    let receipt = cli.execute(SessionRequest::History(HistoryRequest::CheckpointList {}))?;
    let entry = receipt.data["checkpoints"].get(name).ok_or_else(|| {
        SessionError::new(
            SessionErrorKind::NotFound,
            format!("unknown checkpoint {name:?}"),
        )
    })?;
    serde_json::from_value(entry.clone()).map_err(invalid)
}

pub(super) fn checkpoint(
    invocation: &mut Invocation<'_>,
    args: CheckpointArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.existing(args.path, |cli| {
        let (request_id, expected_head) = intent(args.mutation);
        let request = if args.list {
            HistoryRequest::CheckpointList {}
        } else if let Some(name) = args.delete {
            HistoryRequest::CheckpointDelete {
                request_id,
                expected_head,
                name,
            }
        } else {
            HistoryRequest::CheckpointCreate {
                request_id,
                expected_head,
                name: args.name.expect("checkpoint action required"),
                note: args.note,
                overwrite: false,
            }
        };
        match cli.execute(SessionRequest::History(request)) {
            Err(error)
                if args.overwrite
                    && error.kind == SessionErrorKind::InvalidRequest
                    && error.message.ends_with("already exists") =>
            {
                Err(SessionError::new(
                    SessionErrorKind::UnsupportedFeature,
                    "this session engine does not support atomic checkpoint replacement",
                ))
            }
            result => Reply::receipt(result?),
        }
    })
}

pub(super) fn undo(
    invocation: &mut Invocation<'_>,
    args: UndoArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.existing(args.path, |cli| {
        let (request_id, expected_head) = intent(args.mutation);
        let receipt = cli.execute(SessionRequest::History(HistoryRequest::Undo {
            request_id,
            expected_head,
            message: None,
        }))?;
        Ok(Reply::receipt(receipt)?.with_message(args.message))
    })
}

pub(super) fn rollback(
    invocation: &mut Invocation<'_>,
    args: RollbackArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.existing(args.undo.path, |cli| {
        let target = if let Some(name) = args.checkpoint {
            RevisionTarget::Checkpoint(name)
        } else if args.genesis {
            RevisionTarget::Genesis
        } else {
            commit(
                cli,
                args.commit.as_deref().expect("rollback target required"),
            )?
        };
        let (request_id, expected_head) = intent(args.undo.mutation);
        let receipt = cli.execute(SessionRequest::History(HistoryRequest::Rollback {
            request_id,
            expected_head,
            target,
            message: None,
        }))?;
        Ok(Reply::receipt(receipt)?.with_message(args.undo.message))
    })
}
