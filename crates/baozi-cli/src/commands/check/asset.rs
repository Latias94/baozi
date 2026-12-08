//! Validate imported scene structure and report the result.

use std::error::Error;
use std::path::Path;

use baozi::{CancellationToken, ImportReport, Importer};
use serde_json::json;

use crate::cli::CheckArgs;
use crate::commands::{
    Outcome, check_scene_selection, importer, read, with_import_progress, write_import_diagnostics,
};
use crate::output::{OutputContext, diagnostics_json};

pub(super) fn run(
    args: &CheckArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let importer = importer(
        args.import.strict,
        args.import.gltf_strict_preset,
        (&args.import.limits).into(),
        args.scene,
        cancellation,
    );
    let importer = with_import_progress(importer, args.progress && !output.quiet());
    let [input] = args.inputs.as_slice() else {
        return run_batch(args, &importer, cancellation, output);
    };
    let report = read(&importer, input, args.scene, !args.json, output)?;
    validate_scene(&report, input, cancellation)?;
    if args.json {
        output.json(&json!({
            "valid": true,
            "path": input.to_string_lossy(),
            "format": report.format.id,
            "diagnostics": diagnostics_json(&report.diagnostics),
        }))?;
    } else if !output.quiet() {
        output.heading("Valid asset", format_args!(" {}", input.display()))?;
    }
    Ok(Outcome::Success)
}

fn run_batch(
    args: &CheckArgs,
    importer: &Importer,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let total = args.inputs.len();
    let mut files = args.json.then(|| Vec::with_capacity(total));
    let mut failed = 0;
    for (index, input) in args.inputs.iter().enumerate() {
        if cancellation.is_cancelled() {
            return Ok(Outcome::Failed);
        }
        if args.progress && !output.quiet() {
            output.batch_progress(index + 1, total, input.display());
        }
        let imported = importer.read_file(input);
        if cancellation.is_cancelled() {
            return Ok(Outcome::Failed);
        }
        let (format, diagnostics, error) = match imported {
            Ok(report) => {
                let error = check_scene_selection(args.scene, &report)
                    .map_err(|error| format!("validate {}: {error}", input.display()))
                    .and_then(|()| validate_scene(&report, input, cancellation))
                    .err();
                (Some(report.format.id), report.diagnostics, error)
            }
            Err(mut error) => (
                error.format().map(|format| format.id),
                error.take_diagnostics(),
                Some(format!("import {}: {error}", input.display())),
            ),
        };
        if cancellation.is_cancelled() {
            return Ok(Outcome::Failed);
        }
        let valid = error.is_none();
        failed += usize::from(!valid);
        if let Some(files) = &mut files {
            files.push(json!({
                "path": input.to_string_lossy(),
                "valid": valid,
                "format": format,
                "diagnostics": diagnostics_json(&diagnostics),
                "error": error,
            }));
        } else {
            write_import_diagnostics(&diagnostics, output)?;
            if let Some(error) = error {
                output.error(error);
            } else if !output.quiet() {
                output.heading("Valid asset", format_args!(" {}", input.display()))?;
            }
        }
    }

    if let Some(files) = files
        && !cancellation.is_cancelled()
    {
        output.json(&json!({
            "valid": failed == 0,
            "total": total,
            "passed": total - failed,
            "failed": failed,
            "files": files,
        }))?;
    }
    Ok(if failed == 0 {
        Outcome::Success
    } else {
        Outcome::Failed
    })
}

fn validate_scene(
    report: &ImportReport,
    input: &Path,
    cancellation: &CancellationToken,
) -> Result<(), String> {
    report
        .scene
        .validate_with_cancellation(cancellation)
        .map(|_| ())
        .map_err(|error| format!("validate {}: {error}", input.display()))
}
