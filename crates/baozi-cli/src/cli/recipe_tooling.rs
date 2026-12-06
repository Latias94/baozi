use std::path::{Path, PathBuf};

use clap::Args;

use super::FailOn;

#[derive(Args)]
pub(crate) struct CheckArgs {
    /// Recipe files (.bzi or .json). Use - once to read stdin.
    #[arg(value_name = "FILE", required = true)]
    pub(crate) files: Vec<PathBuf>,
    /// Override a declared parameter. Malformed items or repeated keys return status 2.
    #[arg(long = "param", value_name = "KEY=VALUE")]
    pub(crate) params: Vec<String>,
    /// Return status 1 at this severity or higher.
    #[arg(long, value_enum, default_value_t = FailOn::Error)]
    pub(crate) fail_on: FailOn,
    /// Write one structured check report to stdout.
    #[arg(long)]
    pub(crate) json: bool,
}

impl CheckArgs {
    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        check_stdin(&self.files)
    }
}

#[derive(Args)]
pub(crate) struct FmtArgs {
    /// BZI files. Use - to read stdin with --stdout or --check.
    #[arg(value_name = "FILE", required = true)]
    pub(crate) files: Vec<PathBuf>,
    /// Return status 1 if source would change, without writing it.
    #[arg(long)]
    pub(crate) check: bool,
    /// Write formatted source to stdout. Requires exactly one input.
    #[arg(long, conflicts_with_all = ["check", "json"])]
    pub(crate) stdout: bool,
    /// Report changed and unchanged files as JSON.
    #[arg(long)]
    pub(crate) json: bool,
}

impl FmtArgs {
    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        check_stdin(&self.files)?;
        if self.stdout && self.files.len() != 1 {
            return Err("--stdout requires exactly one input");
        }
        if !self.stdout && !self.check && self.files.iter().any(|path| path == Path::new("-")) {
            return Err("stdin requires --stdout or --check");
        }
        Ok(())
    }
}

fn check_stdin(files: &[PathBuf]) -> Result<(), &'static str> {
    if files.iter().filter(|path| *path == Path::new("-")).count() > 1 {
        return Err("stdin (-) may appear only once");
    }
    Ok(())
}
