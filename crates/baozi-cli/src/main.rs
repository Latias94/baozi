#![forbid(unsafe_code)]

mod bake;
mod convert;
mod diff;
mod discovery;
mod inspect;

use std::error::Error;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use baozi::{CancellationToken, Diagnostic, ImportMode, ImportReport, Importer};
use clap::{Args, CommandFactory, Parser, Subcommand, error::ErrorKind};

#[derive(Parser)]
#[command(name = "baozi", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print an asset's scene summary and diagnostics.
    Inspect {
        #[command(flatten)]
        listing: Listing,
        /// Include audited features and their arena IDs.
        #[arg(long)]
        features: bool,
        /// Include surface defects, watertightness, area, and signed volume.
        #[arg(long)]
        quality: bool,
    },
    /// Import an asset and check its scene structure.
    Validate {
        input: PathBuf,
        /// Import using Baozi's strict mode.
        #[arg(long)]
        strict: bool,
    },
    /// List source scenes without importing geometry.
    ListScenes(Listing),
    /// List external assets referenced by the source.
    ListDeps(Listing),
    /// Compare two imported scenes. Returns status 3 when they differ.
    Diff {
        left: PathBuf,
        right: PathBuf,
        /// Compare evaluated world-space positions at this time in seconds.
        #[arg(long, value_parser = finite_seconds, allow_negative_numbers = true)]
        pose_at: Option<f64>,
        /// Absolute numeric tolerance.
        #[arg(long, default_value_t = 1e-5, value_parser = nonnegative_tolerance)]
        tolerance: f32,
        /// Write one JSON report to stdout.
        #[arg(long)]
        json: bool,
    },
    /// Import an asset, apply requested passes, and export by file extension.
    Convert(convert::Convert),
}

#[derive(Args)]
struct Listing {
    input: PathBuf,
    /// Write JSON to stdout.
    #[arg(long)]
    json: bool,
    /// Import using Baozi's strict mode.
    #[arg(long)]
    strict: bool,
}

#[derive(Clone, Copy)]
enum Outcome {
    Success,
    Different,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Command::Convert(args) = &cli.command
        && let Err(conflict) = args.check_flags()
    {
        Cli::command()
            .error(ErrorKind::ArgumentConflict, conflict)
            .exit();
    }
    let cancellation = CancellationToken::new();
    let interrupt = cancellation.clone();
    let mut stderr = io::stderr();
    if let Err(error) = ctrlc::set_handler(move || interrupt.cancel()) {
        let _ = writeln!(stderr, "error: install interrupt handler: {error}");
        return ExitCode::FAILURE;
    }
    let mut stdout = io::stdout().lock();
    let result = run(cli.command, &cancellation, &mut stdout, &mut stderr).and_then(|outcome| {
        stdout.flush()?;
        Ok(outcome)
    });
    match result {
        Ok(Outcome::Success) => ExitCode::SUCCESS,
        Ok(Outcome::Different) => ExitCode::from(3),
        Err(error) => {
            let _ = writeln!(stderr, "error: {error}");
            if cancellation.is_cancelled() {
                ExitCode::from(130)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn run(
    command: Command,
    cancellation: &CancellationToken,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Result<Outcome, Box<dyn Error>> {
    match command {
        Command::Inspect {
            listing:
                Listing {
                    input,
                    json,
                    strict,
                },
            features,
            quality,
        } => {
            let report = read(&importer(strict, cancellation), &input, stderr)?;
            if !json {
                write_import_diagnostics(&report.diagnostics, stderr)?;
            }
            let features = features.then(|| report.scene.inspect_features());
            let quality = quality
                .then(|| {
                    baozi::eval::quality::analyze_scene_quality_with_cancellation(
                        &report.scene,
                        Some(cancellation),
                    )
                })
                .transpose()
                .map_err(|error| format!("inspect quality {}: {error}", input.display()))?;
            check_inspect_cancellation(cancellation)?;
            if json {
                inspect::write_json(&report, features.as_ref(), quality.as_ref(), stdout)?;
            } else {
                inspect::write_text(&report, features.as_ref(), quality.as_ref(), stdout)?;
            }
            check_inspect_cancellation(cancellation)?;
        }
        Command::Validate { input, strict } => {
            let report = read(&importer(strict, cancellation), &input, stderr)?;
            write_import_diagnostics(&report.diagnostics, stderr)?;
            report
                .scene
                .validate()
                .map_err(|error| format!("validate {}: {error}", input.display()))?;
            writeln!(stdout, "Valid asset {}", input.display())?;
        }
        Command::ListScenes(list) => discovery::list_scenes(list, cancellation, stdout)?,
        Command::ListDeps(list) => discovery::list_dependencies(list, cancellation, stdout)?,
        Command::Diff {
            left,
            right,
            pose_at,
            tolerance,
            json,
        } => {
            let importer = importer(false, cancellation);
            let left = read(&importer, &left, stderr)?;
            write_import_diagnostics(&left.diagnostics, stderr)?;
            let right = read(&importer, &right, stderr)?;
            write_import_diagnostics(&right.diagnostics, stderr)?;
            let equal = diff::write_diff(
                &left.scene,
                &right.scene,
                pose_at,
                tolerance,
                json,
                cancellation,
                stdout,
            )?;
            return Ok(if equal {
                Outcome::Success
            } else {
                Outcome::Different
            });
        }
        Command::Convert(args) => args.run(cancellation, stdout, stderr)?,
    }
    Ok(Outcome::Success)
}

fn importer(strict: bool, cancellation: &CancellationToken) -> Importer {
    let mode = if strict {
        ImportMode::Strict
    } else {
        ImportMode::Lenient
    };
    Importer::default()
        .with_mode(mode)
        .with_cancellation(cancellation.clone())
}

fn check_inspect_cancellation(cancellation: &CancellationToken) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "inspect cancelled",
        ));
    }
    Ok(())
}

fn read(
    importer: &Importer,
    path: &Path,
    stderr: &mut impl Write,
) -> Result<ImportReport, Box<dyn Error>> {
    match importer.read_file(path) {
        Ok(report) => Ok(report),
        Err(error) => {
            write_import_diagnostics(error.diagnostics(), stderr)?;
            Err(format!("import {}: {error}", path.display()).into())
        }
    }
}

fn write_import_diagnostics(diagnostics: &[Diagnostic], stderr: &mut impl Write) -> io::Result<()> {
    for diagnostic in diagnostics {
        writeln!(stderr, "import: {diagnostic}")?;
    }
    Ok(())
}

fn finite_seconds(value: &str) -> Result<f64, &'static str> {
    value
        .parse::<f64>()
        .ok()
        .filter(|seconds| seconds.is_finite())
        .ok_or("expected a finite time in seconds")
}

fn nonnegative_tolerance(value: &str) -> Result<f32, &'static str> {
    value
        .parse::<f32>()
        .ok()
        .filter(|tolerance| tolerance.is_finite() && *tolerance >= 0.0)
        .ok_or("expected a finite nonnegative tolerance")
}
