//! Dispatch session CLI commands through the shared transactional engine.

mod delivery;
mod edit;
mod history;
mod host;
mod scene;
mod snapshot;

pub(crate) use host::CliHost;

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use baozi::CancellationToken;
use baozi::session::{
    FsStore, HistoryRequest, QueryKind, Session, SessionControl, SessionError, SessionErrorKind,
    SessionHead, SessionReceipt, SessionRequest, registry,
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::cli::Command;
use crate::cli::session::{DescribeArgs, SessionCommand, SessionPath};
use crate::output::OutputContext;
use crate::session_support::{error_report, open_store, receipt_failed};

use super::Outcome;

struct CliSession {
    session: Session,
    control: SessionControl,
    root: PathBuf,
}

impl CliSession {
    fn new(store: FsStore, cancellation: &CancellationToken, protected_root: PathBuf) -> Self {
        Self {
            session: Session::new(store).with_host(CliHost::default()),
            control: SessionControl {
                cancellation: cancellation.clone(),
                ..SessionControl::default()
            },
            root: protected_root,
        }
    }

    fn execute(&self, request: SessionRequest) -> Result<SessionReceipt, SessionError> {
        self.session.execute(request, &self.control)
    }

    fn diagnostic_head(&self) -> Option<SessionHead> {
        // An interrupted or contended call can still report the last observable HEAD.
        let control = SessionControl {
            lock_timeout: Duration::from_millis(50),
            ..SessionControl::default()
        };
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
    command: Command,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let mut invocation = Invocation {
        cancellation,
        output,
    };
    match command {
        Command::Session(args) => invocation.run_session(args.command),
        Command::Apply(args) => edit::apply(&mut invocation, args),
        Command::CheckoutRecipe(args) => delivery::checkout(&mut invocation, args),
        Command::Checkpoint(args) => history::checkpoint(&mut invocation, args),
        Command::Undo(args) => history::undo(&mut invocation, args),
        Command::Rollback(args) => history::rollback(&mut invocation, args),
        Command::Describe(args) => invocation.describe(args),
        _ => unreachable!("only session commands are dispatched here"),
    }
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

    fn with_message(mut self, message: Option<String>) -> Self {
        if let Some(message) = message {
            self.value["data"]["message"] = Value::String(message);
        }
        self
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
            SessionCommand::Edit(args) => edit::edit(self, *args),
            SessionCommand::Inspect(args) => scene::inspect(self, args),
            SessionCommand::Lint(args) => self.existing(args.path, |cli| {
                let mut verify = edit::verification(&args.verify)?;
                verify.for_export = args.for_export.map(|format| format.extension().into());
                verify.max_texture_size = args.max_texture_size;
                Reply::receipt(cli.execute(SessionRequest::Query(QueryKind::Lint {
                    revision: history::revision(cli, args.at.as_deref())?,
                    verify,
                    delivery: delivery::target(args.target),
                }))?)
            }),
            SessionCommand::Diff(args) => scene::diff(self, args),
            SessionCommand::Build(args) => delivery::build(self, args),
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

    fn describe(&mut self, args: DescribeArgs) -> Result<Outcome, Box<dyn Error>> {
        let result = (|| {
            let mut description = registry::describe(args.op.as_deref())?;
            if let Some(category) = args.category {
                let key = category.key();
                let operations = description[key].take();
                if args.op.is_some() && operations.as_array().is_some_and(Vec::is_empty) {
                    return Err(SessionError::new(
                        SessionErrorKind::NotFound,
                        format!("operation not found in {key}"),
                    ));
                }
                description = json!({ key: operations });
            }
            Reply::value(description)
        })();
        self.write(result, None, args.json)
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
        let control = SessionControl {
            cancellation: self.cancellation.clone(),
            ..SessionControl::default()
        };
        let opened = control.check().and_then(|()| {
            if dry_run {
                let (store, directory) = snapshot::open(
                    &path.session,
                    matches!(mode, OpenMode::OpenOrInit),
                    &control,
                )?;
                Ok((store, Some(directory)))
            } else {
                let store = match mode {
                    OpenMode::Initialize => FsStore::init(&path.session)?,
                    OpenMode::Existing | OpenMode::OpenOrInit => {
                        open_store(&path.session, matches!(mode, OpenMode::OpenOrInit), false)?
                    }
                };
                Ok((store, None))
            }
        });
        let (store, _temporary) = match opened {
            Ok(opened) => opened,
            Err(error) => return self.write(Err(error), None, path.json),
        };
        let protected_root = if dry_run {
            path.session
        } else {
            store.root().to_owned()
        };
        let mut cli = CliSession::new(store, self.cancellation, protected_root);
        let result = if dry_run {
            cli.session.head(&cli.control).and_then(|head| {
                operation(&mut cli).and_then(|reply| snapshot::report(reply, head))
            })
        } else {
            operation(&mut cli)
        };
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
