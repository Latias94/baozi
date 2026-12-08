use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use clap::Args;

use super::{FailOn, ImportArgs};

pub(crate) fn param_pairs(entries: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut seen = BTreeSet::new();
    entries
        .iter()
        .map(|entry| {
            let (key, value) = entry
                .split_once('=')
                .filter(|(key, _)| !key.is_empty())
                .ok_or_else(|| format!("expected --param KEY=VALUE, got {entry:?}"))?;
            if !seen.insert(key) {
                return Err(format!("duplicate --param key {key:?}"));
            }
            Ok((key.to_owned(), value.to_owned()))
        })
        .collect()
}

#[derive(Args)]
pub(crate) struct CheckArgs {
    /// Recipe files (.bzi or .json) or 3D assets. Use - once to read a recipe from stdin.
    #[arg(value_name = "INPUT", required = true)]
    pub(crate) inputs: Vec<PathBuf>,
    /// Override a declared recipe parameter. Malformed items or repeated keys return status 2.
    #[arg(short = 'P', long = "param", value_name = "KEY=VALUE")]
    pub(crate) params: Vec<String>,
    /// Check each bounded parameter at its minimum, default and maximum.
    #[arg(long)]
    pub(crate) sweep_params: bool,
    /// Return status 1 at this recipe diagnostic severity or higher [default: error].
    #[arg(long, value_enum)]
    pub(crate) fail_on: Option<FailOn>,
    /// Write one structured check report to stdout.
    #[arg(long)]
    pub(crate) json: bool,
    /// Report asset import and batch progress to stderr.
    #[arg(long)]
    pub(crate) progress: bool,
    /// Select the zero-based source scene in a glTF, GLB, or VRM asset.
    #[arg(long, value_name = "INDEX")]
    pub(crate) scene: Option<usize>,
    #[command(flatten)]
    pub(crate) import: ImportArgs,
}

impl CheckArgs {
    pub(crate) fn checks_recipes(&self) -> Result<bool, &'static str> {
        let mut recipes = self.inputs.iter().map(|path| {
            path == Path::new("-")
                || path.extension().is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("bzi") || extension.eq_ignore_ascii_case("json")
                })
        });
        let recipe = recipes.next().expect("check requires an input");
        if recipes.any(|other| other != recipe) {
            return Err("cannot mix recipe and 3D asset inputs in one check");
        }
        if recipe {
            check_stdin(&self.inputs)?;
            if self.import.strict
                || self.import.gltf_strict_preset.is_some()
                || self.scene.is_some()
                || self.progress
                || self.import.limits.has_overrides()
            {
                return Err(
                    "--strict, --gltf-strict-preset, --scene, --progress, and import limit flags require 3D asset inputs",
                );
            }
        } else {
            if self.sweep_params {
                return Err("--sweep-params requires recipe inputs");
            }
            if !self.params.is_empty() || self.fail_on.is_some() {
                return Err("--param and --fail-on require recipe inputs");
            }
            if self.import.gltf_strict_preset.is_some() && !self.import.strict {
                return Err("--gltf-strict-preset requires --strict");
            }
        }
        Ok(recipe)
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
