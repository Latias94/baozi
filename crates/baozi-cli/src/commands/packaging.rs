//! Generate distributable shell completions and section 1 manual pages.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use clap::CommandFactory;
use clap_complete::Shell;
use clap_mangen::Man;

use crate::cli::{Cli, CompletionShell};
use crate::output::OutputContext;

pub(super) fn completions(shell: CompletionShell, output: &mut OutputContext) -> io::Result<()> {
    let shell = match shell {
        CompletionShell::Bash => Shell::Bash,
        CompletionShell::Zsh => Shell::Zsh,
        CompletionShell::Fish => Shell::Fish,
        CompletionShell::Powershell => Shell::PowerShell,
        CompletionShell::Elvish => Shell::Elvish,
    };
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "baozi", &mut script);
    output.stdout().write_all(&script)
}

pub(super) fn man(
    directory: Option<&Path>,
    output: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    let mut command = Cli::command();
    command.build();
    let root = Man::new(command.clone());
    let Some(directory) = directory else {
        root.render(output.stdout())?;
        return Ok(());
    };
    fs::create_dir_all(directory)
        .map_err(|error| format!("man {}: {error}", directory.display()))?;
    let source = format!("baozi {}", command.get_version().unwrap_or_default());
    let write = || -> io::Result<()> {
        root.generate_to(directory)?;
        for subcommand in command
            .get_subcommands()
            .filter(|subcommand| !subcommand.is_hide_set())
        {
            generate_tree(subcommand.clone(), directory, &source)?;
        }
        Ok(())
    };
    write().map_err(|error| format!("man {}: {error}", directory.display()).into())
}

fn generate_tree(command: clap::Command, directory: &Path, source: &str) -> io::Result<()> {
    let mut subcommands: Vec<_> = command
        .get_subcommands()
        .filter(|subcommand| !subcommand.is_hide_set())
        .cloned()
        .collect();
    subcommands.sort_unstable_by(|left, right| left.get_name().cmp(right.get_name()));
    Man::new(command).source(source).generate_to(directory)?;
    for subcommand in subcommands {
        generate_tree(subcommand, directory, source)?;
    }
    Ok(())
}
