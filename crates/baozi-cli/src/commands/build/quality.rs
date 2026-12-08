//! Apply the draft surface settings to a resolved file recipe.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use baozi::CancellationToken;
use baozi::model::recipe::text::{
    RecipeFormat, compile_recipe_with_conditioned_imports, recipe_source_payload,
};
use baozi::model::recipe::{NodeDef, ParamValue, TemplateBudget};
use baozi::model::texture::TextureDef;
use baozi::model::{CompileOptions, CompiledModel, ModelBudget, Recipe};

use super::{assets::Resolver, recipe_input};
use crate::cli::BuildQuality;

const MAX_RESOLUTION: u32 = 256;

pub(in crate::commands) fn compile_file(
    path: &Path,
    pairs: &[(String, String)],
    options: &CompileOptions,
    resolver: &mut Resolver<'_>,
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
            let modules = recipe_input::BziModules::for_input(path)?;
            let (source, mut parsed) = recipe_input::parse_bzi(
                &bytes,
                pairs,
                &budget,
                &templates,
                cancellation,
                &modules,
            )?;
            resolver.protect_inputs(modules.into_inputs());
            apply_draft_quality(&mut parsed.resolved.recipe);
            let uses_cleanup = has_cleanup(parsed.recipe());
            let compiled = parsed.compile(source, &budget, options, resolver, control);
            *resolved_params = parsed.resolved.resolved_params;
            Ok((compiled?, uses_cleanup))
        }
    }
}

fn apply_draft_quality(recipe: &mut Recipe) {
    let inherits_gutter: Vec<_> = recipe
        .defs
        .values()
        .map(|def| {
            let (NodeDef::BakeSurfaceMaps { source, .. } | NodeDef::ProjectDecal { source, .. }) =
                def
            else {
                return false;
            };
            matches!(
                recipe.defs.get(source),
                Some(
                    NodeDef::AutoUv { .. }
                        | NodeDef::BakeSurfaceMaps { .. }
                        | NodeDef::ProjectDecal { .. }
                )
            )
        })
        .collect();
    for (def, inherits_gutter) in recipe.defs.values_mut().zip(inherits_gutter) {
        if let NodeDef::BakeSurfaceMaps {
            cavity_ao: Some(ao),
            ..
        } = def
        {
            ao.ray_samples = ao.ray_samples.min(4);
        }
        let (resolution, gutter_px, draft_from_resolution) = match def {
            NodeDef::AutoUv {
                resolution,
                gutter_px,
                draft_from_resolution,
                ..
            } => (resolution, Some(gutter_px), draft_from_resolution),
            NodeDef::BakeSurfaceMaps {
                resolution,
                gutter_px,
                draft_from_resolution,
                ..
            }
            | NodeDef::ProjectDecal {
                resolution,
                gutter_px,
                draft_from_resolution,
                ..
            } => {
                if !inherits_gutter && *resolution > MAX_RESOLUTION {
                    gutter_px.get_or_insert(4);
                }
                (resolution, gutter_px.as_mut(), draft_from_resolution)
            }
            _ => continue,
        };
        if *resolution > MAX_RESOLUTION {
            if let Some(gutter) = gutter_px {
                *gutter = ((u64::from(*gutter) * u64::from(MAX_RESOLUTION))
                    / u64::from(*resolution))
                .max(u64::from(*gutter > 0)) as u32;
            }
            *draft_from_resolution = Some(*resolution);
            *resolution = MAX_RESOLUTION;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_scales_the_atlas_gutter_with_resolution() {
        let mut recipe = Recipe::from_json_bounded(
            br#"{
                "schema_version": 1,
                "defs": {
                    "box": {"op": "box", "size": [1, 1, 1]},
                    "uv": {"op": "auto_uv", "source": "box", "resolution": 1024, "gutter_px": 4},
                    "baked": {"op": "bake_surface_maps", "source": "uv", "resolution": 512, "gutter_px": 12},
                    "small": {"op": "auto_uv", "source": "box", "resolution": 128, "gutter_px": 4},
                    "decal": {
                        "op": "project_decal", "source": "baked", "resolution": 1024,
                        "face_selector": "top",
                        "projection": {"kind": "planar", "origin": [0, 0.5, 0], "u_axis": [1, 0, 0],
                            "v_axis": [0, 0, -1], "width_m": 0.5, "height_m": 0.5, "max_depth_m": 0.01,
                            "front_facing_only": true},
                        "pattern": {"kind": "text", "text": "CH1", "color": [1, 1, 1, 1], "stroke_width": 0.05}
                    }
                },
                "roots": [{"source": "decal"}, {"source": "small"}]
            }"#,
            &ModelBudget::default(),
        )
        .unwrap();

        apply_draft_quality(&mut recipe);

        for (name, expected) in [
            ("uv", (256, Some(1), Some(1024))),
            ("baked", (256, Some(6), Some(512))),
            ("decal", (256, None, Some(1024))),
            ("small", (128, Some(4), None)),
        ] {
            let settings = match recipe.defs[name] {
                NodeDef::AutoUv {
                    resolution,
                    gutter_px,
                    draft_from_resolution,
                    ..
                } => (resolution, Some(gutter_px), draft_from_resolution),
                NodeDef::BakeSurfaceMaps {
                    resolution,
                    gutter_px,
                    draft_from_resolution,
                    ..
                }
                | NodeDef::ProjectDecal {
                    resolution,
                    gutter_px,
                    draft_from_resolution,
                    ..
                } => (resolution, gutter_px, draft_from_resolution),
                _ => unreachable!(),
            };
            assert_eq!(settings, expected, "{name}");
        }
    }
}
