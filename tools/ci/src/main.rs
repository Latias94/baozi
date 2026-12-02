//! Entry point for the local and hosted Baozi CI checks.
#![forbid(unsafe_code)]

mod args;
mod checks;
mod matrix;
mod runner;

use std::{env, process::ExitCode};

use args::{Check, Options};
use runner::{Scratch, workspace_root};

fn main() -> ExitCode {
    let options = match Options::parse(env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("ci: {error}\nRun `cargo ci --help` for usage.");
            return ExitCode::from(2);
        }
    };
    if options.help {
        print!("{}", args::HELP);
        return ExitCode::SUCCESS;
    }
    match run(&options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("ci: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: &Options) -> std::io::Result<bool> {
    let root = workspace_root(options.dry_run)?;
    let scratch = (options.checks.contains(&Check::Package)
        || options.asan && options.checks.contains(&Check::Fuzz))
    .then(|| Scratch::new(options.dry_run))
    .transpose()?;
    let mut plan = checks::plan(&root, options, scratch.as_ref())?;
    Ok(runner::execute(&root, &mut plan, options))
}
