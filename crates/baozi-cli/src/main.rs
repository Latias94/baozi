//! Parse arguments, install cooperative cancellation, and return the CLI status.

#![forbid(unsafe_code)]

mod cli;
mod commands;
mod output;

use std::process::ExitCode;

use baozi::CancellationToken;
use clap::{CommandFactory, Parser, error::ErrorKind};

use crate::cli::{Cli, Command};
use crate::commands::Outcome;
use crate::output::OutputContext;

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Command::Convert(args) = &cli.command
        && let Err(conflict) = args.check_flags()
    {
        Cli::command()
            .error(ErrorKind::ArgumentConflict, conflict)
            .exit();
    }

    let mut output = OutputContext::new(cli.color, cli.command.is_json(), cli.quiet);
    let cancellation = CancellationToken::new();
    let interrupt = cancellation.clone();
    if let Err(error) = ctrlc::set_handler(move || interrupt.cancel()) {
        output.error(format_args!("install interrupt handler: {error}"));
        return ExitCode::FAILURE;
    }

    let result = commands::run(cli.command, &cancellation, &mut output).and_then(|outcome| {
        output.flush()?;
        Ok(outcome)
    });
    if let Err(error) = &result {
        output.error(error);
    }
    if cancellation.is_cancelled() {
        return ExitCode::from(130);
    }
    match result {
        Ok(Outcome::Success) => ExitCode::SUCCESS,
        Ok(Outcome::Different) => ExitCode::from(3),
        Ok(Outcome::Failed) | Err(_) => ExitCode::FAILURE,
    }
}
