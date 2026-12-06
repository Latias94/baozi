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
    let mut command = Cli::command().disable_help_subcommand(true);
    command.build();
    let Some(directory) = directory else {
        root_manual(&command, output.stdout())?;
        return Ok(());
    };
    fs::create_dir_all(directory)
        .map_err(|error| format!("man {}: {error}", directory.display()))?;
    let source = format!("baozi {}", command.get_version().unwrap_or_default());
    let write = || -> io::Result<()> {
        root_manual(&command, &mut fs::File::create(directory.join("baozi.1"))?)?;
        for subcommand in command.get_subcommands().filter(|subcommand| {
            !subcommand.is_hide_set() && !RECIPE_TOOLING.contains(&subcommand.get_name())
        }) {
            generate_tree(subcommand.clone(), directory, &source)?;
        }
        Ok(())
    };
    write().map_err(|error| format!("man {}: {error}", directory.display()).into())
}

const RECIPE_TOOLING: [&str; 2] = ["check", "fmt"];

fn root_manual(command: &clap::Command, output: &mut dyn Write) -> io::Result<()> {
    // The native archive has a fixed manual manifest. Document these two commands inside baozi(1).
    let overview = RECIPE_TOOLING
        .into_iter()
        .fold(command.clone(), |command, name| {
            command.mut_subcommand(name, |subcommand| subcommand.hide(true))
        });
    Man::new(overview).render(output)?;
    for name in RECIPE_TOOLING {
        let subcommand = command
            .find_subcommand(name)
            .expect("recipe tooling command");
        let page = Man::new(subcommand.clone());
        writeln!(output, ".SH \"BAOZI {}\"", name.to_ascii_uppercase())?;
        for render in [
            Man::render_synopsis_section,
            Man::render_description_section,
            Man::render_options_section,
        ] {
            // Render each section as a subsection of this command's entry.
            let mut bytes = Vec::new();
            render(&page, &mut bytes)?;
            let heading = bytes
                .windows(b".SH ".len())
                .position(|window| window == b".SH ")
                .expect("manual section starts with a heading after its prologue");
            output.write_all(b".SS ")?;
            output.write_all(&bytes[heading + b".SH ".len()..])?;
        }
    }
    Ok(())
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
