use baozi_core::{AlphaMode, Material, MetadataValue, ToonFactors, ToonOutlineWidthMode};
use serde_json::json;

use super::binding::{self, Group};
use super::material::{MTOON, bounded_color};
use super::{JsonObject, metadata_map};
use baozi_export::{ExportContext, ExportError};

pub(super) fn write(
    ctx: &mut ExportContext<'_>,
    material: &Material,
    location: &str,
) -> Result<JsonObject, ExportError> {
    let factors = material.toon.unwrap_or_else(|| {
        let mut factors = ToonFactors::default();
        factors.rim_fresnel_power = 5.0;
        factors
    });
    let source = metadata_map(&material.metadata, MTOON);
    let z_write = factors.transparent_with_z_write;
    let queue_range = match (material.alpha_mode, z_write) {
        (AlphaMode::Blend(_), true) => 0..=9,
        (AlphaMode::Blend(_), false) => -9..=0,
        _ => 0..=0,
    };
    let outline_mode = match factors.outline_width_mode {
        ToonOutlineWidthMode::WorldCoordinates => "worldCoordinates",
        ToonOutlineWidthMode::ScreenCoordinates => "screenCoordinates",
        ToonOutlineWidthMode::None
            if factors.outline_width > 0.0 && !material.metadata.contains_key(MTOON) =>
        {
            // Typed outlines authored without an explicit mode use world-space width.
            "worldCoordinates"
        }
        _ => "none",
    };
    let color = |ctx: &mut ExportContext<'_>, field, rgb| bounded_color(ctx, location, field, rgb);
    let mut row = JsonObject::from_iter([
        ("specVersion".into(), json!("1.0")),
        (
            "shadeColorFactor".into(),
            json!(color(ctx, "MToon shadeColorFactor", factors.shade_color)?),
        ),
        ("shadingShiftFactor".into(), json!(factors.shading_shift)),
        ("shadingToonyFactor".into(), json!(factors.shading_toony)),
        (
            "giEqualizationFactor".into(),
            json!(factors.gi_equalization),
        ),
        (
            "matcapFactor".into(),
            json!(color(ctx, "MToon matcapFactor", factors.matcap_color)?),
        ),
        (
            "parametricRimColorFactor".into(),
            json!(color(
                ctx,
                "MToon parametricRimColorFactor",
                factors.rim_color
            )?),
        ),
        (
            "parametricRimFresnelPowerFactor".into(),
            json!(factors.rim_fresnel_power),
        ),
        ("parametricRimLiftFactor".into(), json!(factors.rim_lift)),
        (
            "rimLightingMixFactor".into(),
            json!(factors.rim_lighting_mix),
        ),
        ("outlineWidthMode".into(), json!(outline_mode)),
        ("outlineWidthFactor".into(), json!(factors.outline_width)),
        (
            "outlineColorFactor".into(),
            json!(color(
                ctx,
                "MToon outlineColorFactor",
                factors.outline_color
            )?),
        ),
        (
            "outlineLightingMixFactor".into(),
            json!(factors.outline_lighting_mix),
        ),
    ]);
    if z_write {
        row.insert("transparentWithZWrite".into(), json!(true));
    }
    if factors.render_queue_offset != 0 {
        if queue_range.contains(&i64::from(factors.render_queue_offset)) {
            row.insert(
                "renderQueueOffsetNumber".into(),
                json!(factors.render_queue_offset),
            );
        } else {
            ctx.warn_loss(
                "gltf.mtoon_property",
                format!(
                    "{location} render_queue_offset {} is outside the valid range for its alpha mode",
                    factors.render_queue_offset
                ),
            )?;
        }
    }
    if factors.uv_animation_scroll_x != 0.0 {
        row.insert(
            "uvAnimationScrollXSpeedFactor".into(),
            json!(factors.uv_animation_scroll_x),
        );
    }
    if factors.uv_animation_scroll_y != 0.0 {
        row.insert(
            "uvAnimationScrollYSpeedFactor".into(),
            json!(factors.uv_animation_scroll_y),
        );
    }
    if factors.uv_animation_rotation != 0.0 {
        row.insert(
            "uvAnimationRotationSpeedFactor".into(),
            json!(factors.uv_animation_rotation),
        );
    }
    // Preserve unmodeled extras while keeping typed ToonFactors and texture bindings authoritative.
    for (key, value) in source {
        if key == "specVersion" {
            if !matches!(value, MetadataValue::String(version) if version == "1.0") {
                ctx.warn_loss(
                    "gltf.mtoon_property",
                    format!("{location} has an unsupported MToon specVersion; using 1.0"),
                )?;
            }
            continue;
        }
        if row.contains_key(key)
            || is_typed_property(key)
            || binding::is_slot_field(Group::Extension(MTOON), key)
        {
            continue;
        }
        let value = super::super::metadata_value(ctx, value)?;
        if key == "extensions" && value.as_object().is_some_and(JsonObject::is_empty) {
            continue;
        }
        if key == "extras" {
            row.insert(key.clone(), value);
        } else {
            ctx.warn_loss(
                "gltf.mtoon_property",
                format!("{location} has an unsupported or invalid MToon property {key:?}"),
            )?;
        }
    }
    Ok(row)
}

fn is_typed_property(key: &str) -> bool {
    matches!(
        key,
        "transparentWithZWrite"
            | "renderQueueOffsetNumber"
            | "giEqualizationFactor"
            | "rimLightingMixFactor"
            | "outlineLightingMixFactor"
            | "outlineWidthMode"
            | "uvAnimationScrollXSpeedFactor"
            | "uvAnimationScrollYSpeedFactor"
            | "uvAnimationRotationSpeedFactor"
    )
}
