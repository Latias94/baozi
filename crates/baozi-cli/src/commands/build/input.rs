use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use baozi::CancellationToken;
use baozi::model::recipe::text::{
    RecipeFormat, compile_recipe_with_conditioned_imports, detect_recipe_format,
    recipe_source_payload,
};
use baozi::model::recipe::{NodeDef, ParamValue};
use baozi::model::{CompiledModel, Recipe};

use super::assets::Resolver;
use crate::cli::BuildQuality;
use crate::commands::recipe_input::{self, BziModules, FileCompileOptions};

pub(super) fn compile_stdin(
    pairs: &[(String, String)],
    options: &FileCompileOptions,
    resolver: &mut Resolver<'_>,
    cancellation: &CancellationToken,
    resolved_params: &mut BTreeMap<String, ParamValue>,
) -> Result<(CompiledModel, bool), Box<dyn Error>> {
    let budget = &options.budget;
    let templates = Default::default();
    let bytes = recipe_input::read_stdin(budget.max_recipe_bytes, cancellation)?;
    let control = recipe_input::control(cancellation);
    let prepare = |recipe: &mut Recipe| {
        if options.quality == BuildQuality::Draft {
            super::quality::apply_draft_quality(recipe);
        }
        recipe
            .defs
            .values()
            .any(|def| matches!(def, NodeDef::ConditionExternal { .. }))
    };
    match detect_recipe_format(&bytes) {
        RecipeFormat::Json => {
            let mut resolved = Recipe::from_json_with_cli_params(
                recipe_source_payload(&bytes),
                pairs,
                budget,
                &templates,
            )?;
            let uses_cleanup = prepare(&mut resolved.recipe);
            *resolved_params = resolved.resolved_params;
            let compiled = compile_recipe_with_conditioned_imports(
                &resolved.recipe,
                budget,
                &options.model,
                resolver,
                control,
            )?;
            Ok((compiled, uses_cleanup))
        }
        RecipeFormat::BziText => {
            let modules = BziModules::for_input(Path::new("-"))?;
            let (source, mut parsed) =
                recipe_input::parse_bzi(&bytes, pairs, budget, &templates, cancellation, &modules)?;
            let uses_cleanup = prepare(&mut parsed.resolved.recipe);
            let compiled = parsed.compile(source, budget, &options.model, resolver, control);
            *resolved_params = parsed.resolved.resolved_params;
            Ok((compiled?, uses_cleanup))
        }
        _ => Err("unsupported recipe format".into()),
    }
}
