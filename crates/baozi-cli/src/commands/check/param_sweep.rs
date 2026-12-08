use std::collections::BTreeMap;

use baozi::model::recipe::text::parse_bzi_param_bounds;
use baozi::model::recipe::{ParamDecl, TemplateBudget};

use super::*;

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
