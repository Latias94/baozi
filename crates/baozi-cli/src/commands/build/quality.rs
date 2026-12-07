//! Apply the draft surface settings to a resolved file recipe.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use baozi::CancellationToken;
use baozi::model::external::ExternalAssetResolver;
use baozi::model::recipe::text::{
    RecipeFormat, compile_recipe_with_conditioned_imports, recipe_source_payload,
};
use baozi::model::recipe::{NodeDef, ParamValue, TemplateBudget};
use baozi::model::texture::TextureDef;
use baozi::model::{CompileOptions, CompiledModel, ModelBudget, Recipe};

use super::recipe_input;
use crate::cli::BuildQuality;

pub(super) fn compile_file(
    path: &Path,
    pairs: &[(String, String)],
    options: &CompileOptions,
    resolver: &mut dyn ExternalAssetResolver,
    cancellation: &CancellationToken,
    resolved_params: &mut BTreeMap<String, ParamValue>,
    quality: BuildQuality,
) -> Result<(CompiledModel, bool), Box<dyn Error>> {
    if quality == BuildQuality::Production {
        return recipe_input::compile_file(
            path,
            pairs,
            options,
            resolver,
            cancellation,
            resolved_params,
        );
    }

    let budget = ModelBudget::default();
    let templates = TemplateBudget::default();
    let load_error =
        |error: &dyn std::fmt::Display| format!("read recipe {}: {error}", path.display());
    let (format, bytes) = recipe_input::read(
        path,
        budget.max_recipe_bytes,
        budget.max_recipe_bytes,
        cancellation,
    )
    .map_err(|error| load_error(&error))?;
    let control = recipe_input::control(cancellation);
    let has_cleanup = |recipe: &Recipe| {
        recipe
            .defs
            .values()
            .any(|def| matches!(def, NodeDef::ConditionExternal { .. }))
    };
    match format {
        RecipeFormat::Json => {
            let mut resolved = Recipe::from_json_with_cli_params(
                recipe_source_payload(&bytes),
                pairs,
                &budget,
                &templates,
            )
            .map_err(|error| load_error(&error))?;
            apply_draft_quality(&mut resolved.recipe);
            *resolved_params = resolved.resolved_params;
            let compiled = compile_recipe_with_conditioned_imports(
                &resolved.recipe,
                &budget,
                options,
                resolver,
                control,
            )?;
            Ok((compiled, has_cleanup(&resolved.recipe)))
        }
        RecipeFormat::BziText => {
            let (source, mut parsed) =
                recipe_input::parse_bzi(&bytes, pairs, &budget, &templates, cancellation)?;
            apply_draft_quality(&mut parsed.resolved.recipe);
            let uses_cleanup = has_cleanup(parsed.recipe());
            let compiled = parsed.compile(source, &budget, options, resolver, control);
            *resolved_params = parsed.resolved.resolved_params;
            Ok((compiled?, uses_cleanup))
        }
    }
}

fn apply_draft_quality(recipe: &mut Recipe) {
    const MAX_RESOLUTION: u32 = 256;
    for def in recipe.defs.values_mut() {
        let (resolution, gutter) = match def {
            NodeDef::AutoUv {
                resolution,
                gutter_px,
                ..
            }
            | NodeDef::ProjectDecal {
                resolution,
                gutter_px,
                ..
            } => (resolution, gutter_px),
            NodeDef::BakeSurfaceMaps {
                resolution,
                gutter_px,
                cavity_ao,
                ..
            } => {
                if let Some(ao) = cavity_ao {
                    ao.ray_samples = ao.ray_samples.min(4);
                }
                (resolution, gutter_px)
            }
            _ => continue,
        };
        if *resolution > MAX_RESOLUTION {
            *resolution = MAX_RESOLUTION;
            *gutter = (*gutter).min(4);
        }
    }
    for texture in recipe.textures.values_mut() {
        let (width, height) = match texture {
            TextureDef::Checker { width, height, .. }
            | TextureDef::Stripes { width, height, .. }
            | TextureDef::Grid { width, height, .. }
            | TextureDef::Gradient { width, height, .. }
            | TextureDef::BrushedMetal { width, height, .. }
            | TextureDef::Brick { width, height, .. }
            | TextureDef::MetallicRoughness { width, height, .. }
            | TextureDef::NormalMap { width, height, .. }
            | TextureDef::PerlinFbm { width, height, .. }
            | TextureDef::WorleyCells { width, height, .. } => (width, height),
        };
        *width = (*width).min(MAX_RESOLUTION);
        *height = (*height).min(MAX_RESOLUTION);
    }
}
