use std::error::Error;
use std::io::Write;
use std::path::Path;

use baozi::CancellationToken;
use baozi::import::Severity;
use baozi::model::ModelBudget;
use baozi::model::recipe::text::{
    RecipeFormat, TextCheckReport, TextDiagnostic, TextDiagnosticSeverity as Level,
    TextParseBudget, check_recipe_bzi_with_cli_params, detect_recipe_format, recipe_source_payload,
};
use serde_json::{Value, json};

use crate::cli::{CheckArgs, FailOn};
use crate::output::OutputContext;

use super::{Outcome, recipe_input};

mod asset;
mod json_graph;
mod param_sweep;

struct CheckOptions<'a> {
    budget: ModelBudget,
    limits: TextParseBudget,
    threshold: Level,
    cancellation: &'a CancellationToken,
    json: bool,
}

pub(super) fn run(
    args: CheckArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    match args.checks_recipes() {
        Ok(true) => run_recipes(&args, cancellation, output),
        Ok(false) => asset::run(&args, cancellation, output),
        Err(error) => {
            output.error(error);
            Ok(Outcome::UsageError)
        }
    }
}

fn run_recipes(
    args: &CheckArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let pairs = match recipe_input::param_pairs(&args.params) {
        Ok(pairs) => pairs,
        Err(error) => {
            output.error(error);
            return Ok(Outcome::UsageError);
        }
    };
    let threshold = match args.fail_on.unwrap_or(FailOn::Error) {
        FailOn::Info => Level::Info,
        FailOn::Warning => Level::Warning,
        FailOn::Error => Level::Error,
    };
    let budget = ModelBudget::default();
    let options = CheckOptions {
        limits: TextParseBudget::extended_loop_budget(&budget),
        budget,
        threshold,
        cancellation,
        json: args.json,
    };
    let limits = &options.limits;
    let mut passed = true;
    let mut files = Vec::new();
    let mut cases = Vec::new();
    for file in &args.inputs {
        let loaded = read_file(file, &options.budget, limits, cancellation);
        let (report, sweep_passed) = match loaded {
            Ok((format, bytes)) => {
                let mut report = check_source(file, format, &bytes, &pairs, &options)
                    .unwrap_or_else(|error| {
                        failure("check.input_error", error, limits.max_diagnostics)
                    });
                let sweep_passed = if args.sweep_params
                    && !cancellation.is_cancelled()
                    && !param_sweep::has_static_errors(&report)
                {
                    match param_sweep::run(
                        file, format, &bytes, &pairs, &options, output, &mut cases,
                    ) {
                        Ok(passed) => passed,
                        Err(error) => {
                            if report.passed() {
                                report =
                                    failure("check.param_sweep", error, limits.max_diagnostics);
                            }
                            false
                        }
                    }
                } else {
                    true
                };
                (report, sweep_passed)
            }
            Err(error) => (
                failure("check.input_error", error, limits.max_diagnostics),
                false,
            ),
        };
        let file_passed = !reaches_threshold(&report, threshold) && sweep_passed;
        passed &= file_passed;
        if args.json {
            files.push(file_json(file, file_passed, &report));
        } else {
            write_text(output, file, file_passed, &report)?;
        }
        if cancellation.is_cancelled() {
            break;
        }
    }
    if args.json {
        let mut report = json!({"passed": passed, "files": files});
        if args.sweep_params {
            report["param_sweep"] = json!(cases);
        }
        output.json(&report)?;
    }
    Ok(if passed {
        Outcome::Success
    } else {
        Outcome::Failed
    })
}

fn read_file(
    file: &Path,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    cancellation: &CancellationToken,
) -> Result<(RecipeFormat, Vec<u8>), Box<dyn Error>> {
    Ok(if recipe_input::is_stdin(file) {
        let bytes = recipe_input::read_stdin(budget.max_recipe_bytes, cancellation)?;
        (detect_recipe_format(&bytes), bytes)
    } else {
        recipe_input::read(
            file,
            budget.max_recipe_bytes,
            limits.max_source_bytes,
            cancellation,
        )?
    })
}

fn check_source(
    file: &Path,
    format: RecipeFormat,
    bytes: &[u8],
    pairs: &[(String, String)],
    options: &CheckOptions<'_>,
) -> Result<TextCheckReport, Box<dyn Error>> {
    let control = recipe_input::control(options.cancellation);
    let budget = &options.budget;
    let limits = &options.limits;
    let templates = Default::default();
    Ok(match format {
        RecipeFormat::BziText => check_recipe_bzi_with_cli_params(
            std::str::from_utf8(bytes)?,
            pairs,
            budget,
            limits,
            &templates,
            control,
            &recipe_input::BziModules::for_input(file)?,
        ),
        RecipeFormat::Json => json_graph::check(
            recipe_source_payload(bytes),
            pairs,
            budget,
            &templates,
            control,
            limits.max_diagnostics,
        ),
        _ => return Err("unsupported recipe format".into()),
    })
}

fn reaches_threshold(report: &TextCheckReport, threshold: Level) -> bool {
    report
        .max_dropped_severity
        .is_some_and(|level| level >= threshold)
        || report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity >= threshold)
}

fn failure(code: &'static str, error: impl std::fmt::Display, limit: usize) -> TextCheckReport {
    if limit == 0 {
        return TextCheckReport {
            dropped_diagnostics: 1,
            max_dropped_severity: Some(Level::Error),
            ..TextCheckReport::default()
        };
    }
    TextCheckReport {
        diagnostics: vec![TextDiagnostic {
            code,
            severity: Level::Error,
            message: error.to_string(),
            span: None,
            location: None,
            loop_iterations: Vec::new(),
            hint: None,
        }],
        ..TextCheckReport::default()
    }
}

fn file_json(path: &Path, passed: bool, report: &TextCheckReport) -> Value {
    let diagnostics: Vec<_> = report
        .diagnostics
        .iter()
        .map(|item| {
            json!({
                "code": item.code,
                "severity": item.severity,
                "message": item.message,
                "byte_span": item.span.map(|span| span.start..span.end),
                "line": item.location.map(|place| place.line),
                "column": item.location.map(|place| place.column),
                "loop_iterations": item.loop_iterations,
                "hint": item.hint,
            })
        })
        .collect();
    let stats = report.stats;
    let usage = stats.usage;
    json!({
        "path": path.display().to_string(),
        "passed": passed,
        "diagnostics": diagnostics,
        "dropped_diagnostics": report.dropped_diagnostics,
        "max_dropped_severity": report.max_dropped_severity,
        "lowered_digest": report.lowered_digest,
        "stats": {
            "loop_iterations": stats.loop_iterations,
            "part_instantiations": stats.part_instantiations,
            "fn_calls": stats.fn_calls,
            "eval_steps": stats.eval_steps,
            "usage": {
                "recipe_bytes": usage.recipe_bytes,
                "nodes": usage.nodes,
                "instances": usage.instances,
                "vertices": usage.vertices,
                "triangles": usage.triangles,
                "csg_ops": usage.csg_ops,
                "memory_bytes": usage.memory_bytes,
                "procedural_keyframes": usage.procedural_keyframes,
                "textures": usage.textures,
                "texture_bytes": usage.texture_bytes,
            },
        },
    })
}

fn write_text(
    output: &mut OutputContext,
    path: &Path,
    passed: bool,
    report: &TextCheckReport,
) -> std::io::Result<()> {
    for item in &report.diagnostics {
        let stage = match item.location {
            Some(place) => format!("{}:{}:{}", path.display(), place.line, place.column),
            None => path.display().to_string(),
        };
        let (severity, name) = match item.severity {
            Level::Warning => (Severity::Warning, "warning"),
            Level::Info => (Severity::Info, "info"),
            _ => (Severity::Error, "error"),
        };
        let mut message = format!("{name}[{}]: {}", item.code, item.message);
        for (name, value) in &item.loop_iterations {
            message.push_str(&format!(" ({name}={value})"));
        }
        if let Some(hint) = &item.hint {
            message.push_str(&format!(" (hint: {hint})"));
        }
        output.diagnostic(&stage, severity, message)?;
    }
    if let Some(level) = report.max_dropped_severity {
        let severity = match level {
            Level::Warning => Severity::Warning,
            Level::Info => Severity::Info,
            _ => Severity::Error,
        };
        output.diagnostic(
            &path.display().to_string(),
            severity,
            format_args!(
                "{} additional diagnostics omitted (highest severity: {level:?})",
                report.dropped_diagnostics
            ),
        )?;
    }
    if !output.quiet() {
        let status = if passed { "passed" } else { "failed" };
        writeln!(output.stdout(), "{}: {status}", path.display())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_diagnostics_still_gate_with_zero_retention() {
        let report = failure("test", "failure", 0);
        assert!(report.diagnostics.is_empty());
        assert!(reaches_threshold(&report, Level::Error));
        let warning = TextCheckReport {
            max_dropped_severity: Some(Level::Warning),
            ..report
        };
        assert!(reaches_threshold(&warning, Level::Warning));
        assert!(!reaches_threshold(&warning, Level::Error));
    }
}
