use std::collections::BTreeMap;

use baozi::model::recipe::text::parse_bzi_param_bounds;
use baozi::model::recipe::{ParamDecl, TemplateBudget};

use super::*;

pub(super) fn has_static_errors(report: &TextCheckReport) -> bool {
    // The checker uses one report for source analysis and evaluation of parameter values.
    report.diagnostics.iter().any(|diagnostic| {
        diagnostic.severity == Level::Error
            && diagnostic.loop_iterations.is_empty()
            && (diagnostic.code.starts_with("bzi.module_")
                || diagnostic.code.starts_with("bzi.unknown_")
                || matches!(
                    diagnostic.code,
                    "check.input_error"
                        | "json.cycle_detected"
                        | "json.unknown_reference"
                        | "bzi.syntax_error"
                        | "bzi.unsupported_schema_version"
                        | "bzi.type_mismatch"
                        | "bzi.dimension_mismatch"
                        | "bzi.call_arity"
                        | "bzi.invalid_arity"
                        | "bzi.named_argument"
                        | "bzi.missing_field"
                        | "bzi.missing_return"
                        | "bzi.duplicate_field"
                        | "bzi.duplicate_binding"
                        | "bzi.duplicate_name"
                        | "bzi.duplicate_option"
                        | "bzi.invalid_option"
                        | "bzi.reserved_callable"
                        | "bzi.reserved_keyword"
                        | "bzi.definition_cycle"
                        | "bzi.recursive_call"
                        | "bzi.skinned_mesh_card"
                        | "bzi.invalid_scope"
                        | "bzi.pipe_source"
                        | "bzi.pipe_stage"
                        | "bzi.boolean_operand"
                ))
    })
}

pub(super) fn run(
    file: &Path,
    format: RecipeFormat,
    bytes: &[u8],
    pairs: &[(String, String)],
    options: &CheckOptions<'_>,
    output: &mut OutputContext,
    cases: &mut Vec<Value>,
) -> Result<bool, Box<dyn Error>> {
    let budget = &options.budget;
    let limits = &options.limits;
    let cancellation = options.cancellation;
    let templates = TemplateBudget::default();
    let declarations = match format {
        RecipeFormat::BziText => parse_bzi_param_bounds(
            std::str::from_utf8(bytes)?,
            budget,
            limits,
            &templates,
            recipe_input::control(cancellation),
            &recipe_input::BziModules::for_input(file)?,
        )?,
        RecipeFormat::Json => {
            recipe_input::declarations(std::str::from_utf8(recipe_source_payload(bytes))?)?
        }
        _ => return Err("unsupported recipe format".into()),
    };
    if declarations.len() > templates.max_params {
        return Err("parameter declarations exceed the template budget".into());
    }
    let mut passed = true;
    let mut active: BTreeMap<_, _> = pairs.iter().cloned().collect();
    for (
        name,
        ParamDecl {
            min, default, max, ..
        },
    ) in declarations
    {
        let (Some(min), Some(max)) = (min, max) else {
            continue;
        };
        let prior = active.remove(&name);
        for (case, value) in [("min", min), ("default", default), ("max", max)] {
            if cancellation.is_cancelled() {
                return Ok(false);
            }
            let raw = serde_json::to_string(&value)?;
            active.insert(name.clone(), raw);
            let overrides = active
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect::<Vec<_>>();
            let report =
                check_source(file, format, bytes, &overrides, options).unwrap_or_else(|error| {
                    failure("check.input_error", error, limits.max_diagnostics)
                });
            let case_passed = !reaches_threshold(&report, options.threshold);
            passed &= case_passed;
            if options.json {
                let mut result = file_json(file, case_passed, &report);
                result["param"] = json!(name);
                result["case"] = json!(case);
                result["value"] = json!(value);
                cases.push(result);
            } else {
                writeln!(
                    output.stdout(),
                    "Sweep {}: {name} {case} = {}",
                    file.display(),
                    serde_json::to_string(&value)?
                )?;
                write_text(output, file, case_passed, &report)?;
            }
        }
        active.remove(&name);
        if let Some(value) = prior {
            active.insert(name, value);
        }
    }
    Ok(passed)
}
