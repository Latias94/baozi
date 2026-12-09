//! Apply the draft surface settings to a resolved file recipe.

use baozi::model::Recipe;
use baozi::model::recipe::NodeDef;
use baozi::model::texture::TextureDef;

const MAX_RESOLUTION: u32 = 256;

pub(in crate::commands) fn apply_draft_quality(recipe: &mut Recipe) {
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
            _ => continue,
        };
        *width = (*width).min(MAX_RESOLUTION);
        *height = (*height).min(MAX_RESOLUTION);
    }
}

#[cfg(test)]
mod tests {
    use baozi::model::ModelBudget;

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
