//! Dispatch session CLI commands through the shared transactional engine.

mod delivery;
mod edit;
mod history;
mod host;
mod scene;
mod snapshot;

#[cfg(test)]
#[path = "../../tests/support/m5_legacy_contact.rs"]
mod legacy_contact;

pub(crate) use host::CliHost;

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use baozi::CancellationToken;
use baozi::model::recipe::text::EXTENDED_MAX_TOTAL_LOOP_ITERATIONS;
use baozi::session::{
    FsStore, HistoryRequest, QueryKind, Session, SessionBudget, SessionControl, SessionError,
    SessionErrorKind, SessionHead, SessionReceipt, SessionRequest, Store, VerifySpec,
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::cli::session::{SessionCommand, SessionLintArgs, SessionPath};
use crate::output::OutputContext;
use crate::session_support::{error_report, open_store, receipt_failed};

use super::Outcome;

struct CliSession {
    session: Session,
    control: SessionControl,
    root: PathBuf,
    dry_run: bool,
}

impl CliSession {
    fn new(store: impl Into<Store>, control: SessionControl, root: PathBuf, dry_run: bool) -> Self {
        Self {
            session: Session::new(store)
                .with_budget(
                    SessionBudget::default()
                        .with_extended_loop_budget(EXTENDED_MAX_TOTAL_LOOP_ITERATIONS),
                )
                .with_host(CliHost::default()),
            control,
            root,
            dry_run,
        }
    }

    fn execute(&self, request: SessionRequest) -> Result<SessionReceipt, SessionError> {
        if self.dry_run {
            self.session.dry_run_execute(request, &self.control)
        } else {
            self.session.execute(request, &self.control)
        }
    }

    fn lint(&self, args: &SessionLintArgs, mut verify: VerifySpec) -> CliResult {
        verify.for_export = args.for_export.map(|format| format.extension().into());
        verify.max_texture_size = args.max_texture_size;
        Reply::receipt(self.execute(SessionRequest::Query(QueryKind::Lint {
            revision: history::revision(self, args.at.as_deref())?,
            verify,
            delivery: delivery::target(args.target),
        }))?)
    }

    fn diagnostic_head(&self) -> Option<SessionHead> {
        // An interrupted or contended call can still report the last observable HEAD.
        let mut control = SessionControl::default();
        control.lock_timeout = Duration::from_millis(50);
        self.session.head(&control).ok()
    }
}

#[derive(Clone, Copy)]
enum OpenMode {
    Existing,
    Initialize,
    OpenOrInit,
}

pub(super) fn run(
    command: SessionCommand,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    Invocation {
        cancellation,
        output,
    }
    .run_session(command)
}

struct Invocation<'a> {
    cancellation: &'a CancellationToken,
    output: &'a mut OutputContext,
}

struct Reply {
    value: Value,
    outcome: Outcome,
}

type CliResult = Result<Reply, SessionError>;

impl Reply {
    fn receipt(receipt: SessionReceipt) -> CliResult {
        let outcome = if receipt_failed(&receipt) {
            Outcome::Failed
        } else {
            Outcome::Success
        };
        Ok(Self {
            value: encode(receipt)?,
            outcome,
        })
    }

    fn value(value: impl Serialize) -> CliResult {
        Ok(Self {
            value: encode(value)?,
            outcome: Outcome::Success,
        })
    }
}

impl Invocation<'_> {
    fn run_session(&mut self, command: SessionCommand) -> Result<Outcome, Box<dyn Error>> {
        match command {
            SessionCommand::Init { directory, json } => self.with_store(
                SessionPath {
                    session: directory,
                    json,
                },
                OpenMode::Initialize,
                false,
                |cli| {
                    Reply::receipt(cli.execute(SessionRequest::History(HistoryRequest::Status {}))?)
                },
            ),
            SessionCommand::Status(path) => self.existing(path, |cli| {
                Reply::receipt(cli.execute(SessionRequest::History(HistoryRequest::Status {}))?)
            }),
            SessionCommand::Log(args) => self.existing(args.path, |cli| {
                Reply::receipt(cli.execute(SessionRequest::History(HistoryRequest::Log {
                    before: args.cursor,
                    limit: usize::from(args.limit),
                }))?)
            }),
            SessionCommand::Apply(args) => edit::apply(self, *args),
            SessionCommand::Edit(args) => edit::edit(self, *args),
            SessionCommand::Checkout(args) => delivery::checkout(self, args),
            SessionCommand::Checkpoint(args) => history::checkpoint(self, args),
            SessionCommand::Undo(args) => history::undo(self, args),
            SessionCommand::Rollback(args) => history::rollback(self, args),
            SessionCommand::Inspect(args) => scene::inspect(self, args),
            SessionCommand::Lint(args) => {
                let path = SessionPath {
                    session: args.path.session.clone(),
                    json: args.path.json,
                };
                self.existing(path, |cli| {
                    cli.lint(&args, edit::verification(&args.verify)?)
                })
            }
            SessionCommand::Diff(args) => scene::diff(self, args),
            SessionCommand::Build(args) => delivery::build(self, *args),
            SessionCommand::Materialize(args) => delivery::retained(self, args),
            SessionCommand::Recover { path, recreate } => self.existing(path, |cli| {
                let recovery = cli.session.recover(recreate, &cli.control)?;
                let mut value = encode(&recovery)?;
                value["committed"] = json!(recovery.recreated);
                Reply::value(value)
            }),
            SessionCommand::Gc(path) => {
                self.existing(path, |cli| Reply::value(cli.session.gc(&cli.control)?))
            }
        }
    }

    fn existing(
        &mut self,
        path: SessionPath,
        operation: impl FnOnce(&mut CliSession) -> CliResult,
    ) -> Result<Outcome, Box<dyn Error>> {
        self.with_store(path, OpenMode::Existing, false, operation)
    }

    fn with_store(
        &mut self,
        path: SessionPath,
        mode: OpenMode,
        dry_run: bool,
        operation: impl FnOnce(&mut CliSession) -> CliResult,
    ) -> Result<Outcome, Box<dyn Error>> {
        let mut control = SessionControl::default();
        control.cancellation = self.cancellation.clone();
        let opened = control.check().and_then(|()| {
            if dry_run {
                return snapshot::open(
                    &path.session,
                    matches!(mode, OpenMode::OpenOrInit),
                    control,
                );
            }
            let store = match mode {
                OpenMode::Initialize => FsStore::init(&path.session)?,
                OpenMode::Existing | OpenMode::OpenOrInit => open_store(
                    &path.session,
                    matches!(mode, OpenMode::OpenOrInit),
                    false,
                    &control,
                )?,
            };
            let root = store.root().to_owned();
            Ok(CliSession::new(store, control, root, false))
        });
        let mut cli = match opened {
            Ok(cli) => cli,
            Err(error) => return self.write(Err(error), None, path.json),
        };
        let result = operation(&mut cli).map(|reply| {
            if dry_run {
                snapshot::report(reply)
            } else {
                reply
            }
        });
        let head = result.is_err().then(|| cli.diagnostic_head()).flatten();
        self.write(result, head.as_ref(), path.json)
    }

    fn write(
        &mut self,
        result: CliResult,
        head: Option<&SessionHead>,
        json_output: bool,
    ) -> Result<Outcome, Box<dyn Error>> {
        match result {
            Ok(reply) => {
                if json_output || !self.output.quiet() {
                    self.output.json(&reply.value)?;
                }
                if !json_output && matches!(reply.outcome, Outcome::Failed) {
                    for failure in reply.value["gate_failures"]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        if let Some(message) = failure["message"].as_str() {
                            self.output.error(message);
                        }
                    }
                    if let Some(message) =
                        reply.value["materialization"]["error"]["message"].as_str()
                    {
                        self.output.error(message);
                    }
                }
                Ok(reply.outcome)
            }
            Err(error) => {
                if json_output {
                    self.output.json(&error_report(&error, head))?;
                } else {
                    self.output.error(&error);
                }
                Ok(Outcome::Failed)
            }
        }
    }
}

fn invalid(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRequest, message)
}

fn encode(value: impl Serialize) -> Result<Value, SessionError> {
    serde_json::to_value(value).map_err(invalid)
}
