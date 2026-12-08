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
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use baozi::CancellationToken;
use baozi::model::recipe::text::{BuiltinModuleResolver, ModuleResolver};
use baozi::session::{
    FsStore, HistoryRequest, QueryKind, Session, SessionControl, SessionError, SessionErrorKind,
    SessionHead, SessionReceipt, SessionRequest, Store, VerifySpec, registry,
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::cli::session::{
    CheckoutArgs, CheckoutFormatArg, DescribeArgs, SessionCommand, SessionLintArgs, SessionPath,
};
use crate::cli::{BuildArgs, Command};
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
            session: Session::new(store).with_host(CliHost::default()),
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
        Command::CheckoutRecipe(args) => delivery::checkout(&mut invocation, args, false),
        Command::Checkpoint(args) => history::checkpoint(&mut invocation, args),
        Command::Undo(args) => history::undo(&mut invocation, args),
        Command::Rollback(args) => history::rollback(&mut invocation, args),
        Command::Describe(args) => invocation.describe(args),
        _ => unreachable!("only session commands are dispatched here"),
    }
}

pub(super) fn checkout_from_build(
    args: BuildArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let out = args.checkout_recipe.expect("parsed checkout path");
    let format = if super::recipe_input::has_extension(&out, "bzi") {
        CheckoutFormatArg::Bzi
    } else {
        CheckoutFormatArg::Json
    };
    let checkout = CheckoutArgs {
        path: SessionPath {
            session: args.session.expect("checkout requires a session"),
            json: args.json,
        },
        at: None,
        out,
        lock_out: None,
        template: args.template,
        format,
        overwrite: args.overwrite,
    };
    delivery::checkout(
        &mut Invocation {
            cancellation,
            output,
        },
        checkout,
        args.dry_run,
    )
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
            SessionCommand::Edit(args) => edit::edit(self, *args),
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

    fn describe(&mut self, args: DescribeArgs) -> Result<Outcome, Box<dyn Error>> {
        const FASTENERS: (&str, &str) = ("std/fasteners", "iso");
        const PROFILES: (&str, &str) = ("std/profiles", "prof");
        match args.op.as_deref() {
            Some("std") => return self.describe_modules(&[FASTENERS, PROFILES], &args),
            Some("std/fasteners") => return self.describe_modules(&[FASTENERS], &args),
            Some("std/profiles") => return self.describe_modules(&[PROFILES], &args),
            _ => {}
        }
        let result = (|| {
            let operation = args.op.as_deref().map(|op| match op {
                "set_material" => "upsert_material",
                "set_texture" => "upsert_texture",
                "add_root" | "add_mating" => "upsert_root",
                _ => op,
            });
            let mut description = registry::describe(operation)?;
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

    fn describe_modules(
        &mut self,
        topics: &[(&str, &str)],
        args: &DescribeArgs,
    ) -> Result<Outcome, Box<dyn Error>> {
        if args.category.is_some() {
            return self.write(
                Err(invalid("--category applies to registry topics")),
                None,
                args.json,
            );
        }
        let modules = topics
            .iter()
            .map(|&(name, alias)| StandardModule::load(name, alias))
            .collect::<Result<Vec<_>, _>>();
        let modules = match modules {
            Ok(modules) => modules,
            Err(error) => return self.write(Err(error), None, args.json),
        };
        if args.json {
            self.output.json(&json!({ "modules": modules }))?;
        } else if !self.output.quiet() {
            for (index, module) in modules.iter().enumerate() {
                if index != 0 {
                    writeln!(self.output.stdout())?;
                }
                self.output.heading(module.name, "")?;
                writeln!(self.output.stdout(), "  {}", module.import)?;
                for export in &module.exports {
                    writeln!(self.output.stdout(), "  {export}")?;
                }
            }
        }
        Ok(Outcome::Success)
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

#[derive(Serialize)]
struct StandardModule<'a> {
    name: &'a str,
    import: String,
    exports: Vec<String>,
}

impl<'a> StandardModule<'a> {
    fn load(name: &'a str, alias: &str) -> Result<Self, SessionError> {
        let source = BuiltinModuleResolver.load(name).map_err(invalid)?;
        // Embedded modules put each top-level export's signature on one line.
        let exports = source
            .lines()
            .filter_map(|line| {
                let delimiter = if line.starts_with("fn ") || line.starts_with("part ") {
                    " {"
                } else if line.starts_with("let ") {
                    " ="
                } else {
                    return None;
                };
                line.split_once(delimiter)
                    .map(|(signature, _)| signature.to_owned())
            })
            .collect();
        Ok(Self {
            name,
            import: format!("use \"{name}\" as {alias}"),
            exports,
        })
    }
}

fn invalid(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRequest, message)
}

fn encode(value: impl Serialize) -> Result<Value, SessionError> {
    serde_json::to_value(value).map_err(invalid)
}
