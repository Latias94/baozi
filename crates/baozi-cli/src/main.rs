//! Parse arguments, install cooperative cancellation, and return the CLI status.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod cli;
mod commands;
mod mcp;
mod output;
mod session_support;
mod sha256;

use std::process::ExitCode;

use baozi::CancellationToken;
use clap::{CommandFactory, Parser, error::ErrorKind};

use crate::cli::{Cli, Command};
use crate::commands::Outcome;
use crate::output::OutputContext;

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(conflict) = cli.command.check_flags() {
        Cli::command()
            .error(ErrorKind::ArgumentConflict, conflict)
            .exit();
    }
    if let Err(error) = cli.command.check_params() {
        Cli::command().error(ErrorKind::InvalidValue, error).exit();
    }

    let command = match cli.command {
        Command::Mcp(args) => return mcp::run(args),
        command => command,
    };
    let mut output = OutputContext::new(cli.color, command.is_json(), cli.quiet);
    let cancellation = CancellationToken::new();
    let interrupt = cancellation.clone();
    if let Err(error) = ctrlc::set_handler(move || interrupt.cancel()) {
        output.error(format_args!("install interrupt handler: {error}"));
        return ExitCode::FAILURE;
    }

    let result = commands::run(command, &cancellation, &mut output).and_then(|outcome| {
        output.flush()?;
        Ok(outcome)
    });
    if let Err(error) = &result
        && !output.stdout_broken_pipe()
    {
        output.error(error);
    }
    if cancellation.is_cancelled() {
        return ExitCode::from(130);
    }
    match result {
        Ok(Outcome::Success) => ExitCode::SUCCESS,
        Ok(Outcome::UsageError) => ExitCode::from(2),
        Ok(Outcome::Different) => ExitCode::from(3),
        Err(_) if output.stdout_broken_pipe() => ExitCode::SUCCESS,
        Ok(Outcome::Failed) | Err(_) => ExitCode::FAILURE,
    }
}
