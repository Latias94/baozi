use std::ops::RangeInclusive;

use baozi_core::{AlphaMode, Material, MetadataValue, ToonFactors};
use serde_json::{Value, json};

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
    let z_write = matches!(
        source.get("transparentWithZWrite"),
        Some(MetadataValue::Bool(true))
    );
    let queue_range = match (material.alpha_mode, z_write) {
        (AlphaMode::Blend(_), true) => 0..=9,
        (AlphaMode::Blend(_), false) => -9..=0,
        _ => 0..=0,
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
        ("outlineWidthFactor".into(), json!(factors.outline_width)),
        (
            "outlineColorFactor".into(),
            json!(color(
                ctx,
                "MToon outlineColorFactor",
                factors.outline_color
            )?),
        ),
    ]);
    // The importer retains the complete MToon object. Only validated non-reference
    // properties can come from it. Texture indices and their transforms are written
    // from the typed bindings, which use current Scene IDs.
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
        if row.contains_key(key) || binding::is_slot_field(Group::Extension(MTOON), key) {
            continue;
        }
        let value = super::super::metadata_value(ctx, value)?;
        if key == "extensions" && value.as_object().is_some_and(JsonObject::is_empty) {
            continue;
        }
        if supported_property(key, &value, &queue_range) {
            row.insert(key.clone(), value);
        } else {
            ctx.warn_loss(
                "gltf.mtoon_property",
                format!("{location} has an unsupported or invalid MToon property {key:?}"),
            )?;
        }
    }
    if factors.outline_width > 0.0 && !material.metadata.contains_key(MTOON) {
        // Typed outlines authored without an imported mode use the world-space width.
        row.insert("outlineWidthMode".into(), json!("worldCoordinates"));
    }
    Ok(row)
}

fn supported_property(key: &str, value: &Value, queue_range: &RangeInclusive<i64>) -> bool {
    match key {
        "extras" => true,
        "transparentWithZWrite" => value.is_boolean(),
        "renderQueueOffsetNumber" => value
            .as_i64()
            .is_some_and(|value| queue_range.contains(&value)),
        "giEqualizationFactor" | "rimLightingMixFactor" | "outlineLightingMixFactor" => value
            .as_f64()
            .is_some_and(|value| (0.0..=1.0).contains(&value)),
        "outlineWidthMode" => matches!(
            value.as_str(),
            Some("none" | "worldCoordinates" | "screenCoordinates")
        ),
        "uvAnimationScrollXSpeedFactor"
        | "uvAnimationScrollYSpeedFactor"
        | "uvAnimationRotationSpeedFactor" => value.as_f64().is_some_and(f64::is_finite),
        _ => false,
    }
}
