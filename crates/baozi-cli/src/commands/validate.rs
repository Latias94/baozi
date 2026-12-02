//! Validate imported scene structure and report the result.

use std::error::Error;

use baozi::CancellationToken;
use serde_json::json;

use super::{importer, read};
use crate::cli::ValidateArgs;
use crate::output::{OutputContext, diagnostics_json};

pub(super) fn run(
    args: ValidateArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    let importer = importer(
        args.import.strict,
        (&args.import.limits).into(),
        args.scene,
        cancellation,
    );
    let report = read(&importer, &args.input, args.scene, !args.json, output)?;
    report
        .scene
        .validate()
        .map_err(|error| format!("validate {}: {error}", args.input.display()))?;
    if args.json {
        output.json(&json!({
            "valid": true,
            "path": args.input.to_string_lossy(),
            "format": report.format.id,
            "diagnostics": diagnostics_json(&report.diagnostics),
        }))?;
    } else if !output.quiet() {
        output.heading("Valid asset", format_args!(" {}", args.input.display()))?;
    }
    Ok(())
}
