use baozi_core::{
    ColorInterpretation, MetadataMap, MetadataValue, TextureBinding, TextureBlendOp,
    TextureChannelSwizzle as Swizzle, TextureRole, TextureTransform, Vec2,
};
use serde_json::{Value, json};

use super::material::{
    ANISOTROPY, CLEARCOAT, DIFFUSE_TRANSMISSION, IRIDESCENCE, MTOON, PBR, SHEEN, SPEC_GLOSS,
    SPECULAR, TRANSMISSION, VOLUME,
};
use super::{
    Builder, JsonObject, Target, appearance_host_object, appearance_object, extension_metadata_key,
    metadata_map, warn_metadata_loss,
};
use baozi_export::{ExportContext, ExportError};

const TRANSFORM: &str = "KHR_texture_transform";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Material,
    Pbr,
    Extension(&'static str),
}

#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub(super) group: Group,
    pub(super) field: &'static str,
    swizzle: Swizzle,
    color: ColorInterpretation,
    strength: Option<&'static str>,
}

impl Slot {
    const fn color(group: Group, field: &'static str, swizzle: Swizzle) -> Self {
        Self {
            group,
            field,
            swizzle,
            color: ColorInterpretation::SrgbColor,
            strength: None,
        }
    }

    const fn data(group: Group, field: &'static str, swizzle: Swizzle) -> Self {
        Self {
            group,
            field,
            swizzle,
            color: ColorInterpretation::Data,
            strength: None,
        }
    }

    const fn with_strength(mut self, field: &'static str) -> Self {
        self.strength = Some(field);
        self
    }

    pub(super) fn metadata(self, material: &MetadataMap) -> &MetadataMap {
        let group = match self.group {
            Material => material,
            Pbr => metadata_map(material, PBR),
            Ext(name) => metadata_map(material, name),
        };
        metadata_map(group, self.field)
    }
}

use Group::{Extension as Ext, Material, Pbr};
use TextureRole::*;

pub(super) const SLOTS: &[(TextureRole, Slot)] = &[
    (
        BaseColor,
        Slot::color(Pbr, "baseColorTexture", Swizzle::RGBA),
    ),
    (
        MetallicRoughness,
        Slot::data(Pbr, "metallicRoughnessTexture", Swizzle::BLUE_GREEN),
    ),
    (
        Normal,
        Slot::data(Material, "normalTexture", Swizzle::RGB).with_strength("scale"),
    ),
    (
        Occlusion,
        Slot::data(Material, "occlusionTexture", Swizzle::RED).with_strength("strength"),
    ),
    (
        Emissive,
        Slot::color(Material, "emissiveTexture", Swizzle::RGB),
    ),
    (
        Clearcoat,
        Slot::data(Ext(CLEARCOAT), "clearcoatTexture", Swizzle::RED),
    ),
    (
        ClearcoatRoughness,
        Slot::data(Ext(CLEARCOAT), "clearcoatRoughnessTexture", Swizzle::GREEN),
    ),
    (
        ClearcoatNormal,
        Slot::data(Ext(CLEARCOAT), "clearcoatNormalTexture", Swizzle::RGB).with_strength("scale"),
    ),
    (
        SheenColor,
        Slot::color(Ext(SHEEN), "sheenColorTexture", Swizzle::RGB),
    ),
    (
        SheenRoughness,
        Slot::data(Ext(SHEEN), "sheenRoughnessTexture", Swizzle::ALPHA),
    ),
    (
        SpecularFactor,
        Slot::data(Ext(SPECULAR), "specularTexture", Swizzle::ALPHA),
    ),
    (
        SpecularColor,
        Slot::color(Ext(SPECULAR), "specularColorTexture", Swizzle::RGB),
    ),
    (
        Transmission,
        Slot::data(Ext(TRANSMISSION), "transmissionTexture", Swizzle::RED),
    ),
    (
        DiffuseTransmission,
        Slot::data(
            Ext(DIFFUSE_TRANSMISSION),
            "diffuseTransmissionTexture",
            Swizzle::ALPHA,
        ),
    ),
    (
        DiffuseTransmissionColor,
        Slot::color(
            Ext(DIFFUSE_TRANSMISSION),
            "diffuseTransmissionColorTexture",
            Swizzle::RGB,
        ),
    ),
    (
        Thickness,
        Slot::data(Ext(VOLUME), "thicknessTexture", Swizzle::GREEN),
    ),
    (
        Anisotropy,
        Slot::data(Ext(ANISOTROPY), "anisotropyTexture", Swizzle::RGB),
    ),
    (
        Iridescence,
        Slot::data(Ext(IRIDESCENCE), "iridescenceTexture", Swizzle::RED),
    ),
    (
        IridescenceThickness,
        Slot::data(
            Ext(IRIDESCENCE),
            "iridescenceThicknessTexture",
            Swizzle::GREEN,
        ),
    ),
    (
        Diffuse,
        Slot::color(Ext(SPEC_GLOSS), "diffuseTexture", Swizzle::RGBA),
    ),
    (
        SpecularGlossiness,
        Slot::color(Ext(SPEC_GLOSS), "specularGlossinessTexture", Swizzle::RGBA),
    ),
    (
        ShadeColor,
        Slot::color(Ext(MTOON), "shadeMultiplyTexture", Swizzle::RGB),
    ),
    (
        ShadingShift,
        Slot::data(Ext(MTOON), "shadingShiftTexture", Swizzle::RED).with_strength("scale"),
    ),
    (
        Matcap,
        Slot::color(Ext(MTOON), "matcapTexture", Swizzle::RGB),
    ),
    (
        Rim,
        Slot::color(Ext(MTOON), "rimMultiplyTexture", Swizzle::RGB),
    ),
    (
        OutlineWidth,
        Slot::data(Ext(MTOON), "outlineWidthMultiplyTexture", Swizzle::GREEN),
    ),
    (
        UvAnimationMask,
        Slot::data(Ext(MTOON), "uvAnimationMaskTexture", Swizzle::BLUE),
    ),
];

pub(super) fn slot(role: TextureRole) -> Option<Slot> {
    SLOTS
        .iter()
        .find_map(|&(candidate, slot)| (role == candidate).then_some(slot))
}

pub(super) fn roles() -> impl Iterator<Item = TextureRole> {
    SLOTS.iter().map(|(role, _)| *role)
}

pub(super) fn is_slot_field(group: Group, field: &str) -> bool {
    SLOTS
        .iter()
        .any(|(_, slot)| slot.group == group && slot.field == field)
}

pub(super) fn warn_omitted_extensions(
    ctx: &mut ExportContext<'_>,
    slot: Slot,
    metadata: &MetadataMap,
    location: &str,
) -> Result<(), ExportError> {
    let warn = |ctx: &mut ExportContext<'_>, key| {
        warn_metadata_loss(
            ctx,
            "gltf.appearance_extension",
            &format!("{location} {}", slot.field),
            key,
        )
    };
    for (key, value) in metadata {
        ctx.check_cancelled()?;
        if key == "extensions"
            && let MetadataValue::Map(extensions) = value
        {
            // MToon retains the original glTF extensions object in its slot metadata.
            for name in extensions.keys() {
                ctx.check_cancelled()?;
                warn(ctx, name)?;
            }
        } else if extension_metadata_key(key) {
            warn(ctx, key)?;
        }
    }
    Ok(())
}

pub(super) fn write<'scene>(
    builder: &mut Builder<'scene, '_>,
    binding: TextureBinding,
    slot: Slot,
    texture: usize,
    metadata: &'scene MetadataMap,
    location: &str,
    target: Target,
) -> Result<Option<JsonObject>, ExportError> {
    let problem = if binding.blend_op != TextureBlendOp::Replace {
        Some("uses an unsupported blend operation")
    } else if binding.swizzle != slot.swizzle {
        Some("uses a channel swizzle that differs from the glTF slot layout")
    } else if binding.color_interpretation != slot.color {
        Some("uses a color interpretation that differs from the glTF slot layout")
    } else if slot.strength.is_none() && binding.strength != 1.0 {
        Some("uses a texture strength that the glTF slot cannot store")
    } else {
        None
    };
    if let Some(problem) = problem {
        builder
            .ctx
            .warn_loss("gltf.texture_binding", format!("{location} {problem}"))?;
        return Ok(None);
    }
    let Some(offset) = folded_offset(binding.transform) else {
        builder.ctx.warn_loss(
            "gltf.texture_transform",
            format!("{location} pivot-adjusted offset exceeds the finite f32 range"),
        )?;
        return Ok(None);
    };

    let source_mtoon = slot.group == Ext(MTOON);
    let mut info = appearance_host_object(builder, target, None, metadata, location, |field| {
        matches!(field, TRANSFORM | "texCoord")
            || source_mtoon && matches!(field, "index" | "scale" | "extensions")
    })?;
    info.insert("index".into(), json!(texture));
    if let Some(field) = slot.strength.filter(|_| binding.strength != 1.0) {
        info.insert(field.into(), json!(binding.strength));
    }

    let transform_metadata = if source_mtoon {
        let extensions = metadata_map(metadata, "extensions");
        for (key, value) in extensions
            .iter()
            .filter(|(key, _)| key.as_str() != TRANSFORM)
        {
            if !builder.extensions.contains(key) {
                builder.ctx.warn_loss(
                    "gltf.appearance_extension",
                    format!("{location} has unsupported extension {key:?}"),
                )?;
            } else if !metadata.contains_key(key) {
                builder.extension_metadata(
                    Some(target),
                    key,
                    value,
                    "gltf.appearance_extension",
                    location,
                )?;
            }
        }
        metadata_map(extensions, TRANSFORM)
    } else {
        metadata_map(metadata, TRANSFORM)
    };
    let has_uv_override = texture_coordinate(transform_metadata).is_some();
    let core_uv = if has_uv_override {
        texture_coordinate(metadata)
    } else {
        (binding.uv_set != 0).then_some(binding.uv_set)
    };
    if let Some(core_uv) = core_uv {
        info.insert("texCoord".into(), json!(core_uv));
    }
    let mut transform =
        appearance_object(builder.ctx, None, transform_metadata, location, |field| {
            field == "texCoord" || source_mtoon && matches!(field, "offset" | "rotation" | "scale")
        })?;
    if has_uv_override {
        transform.insert("texCoord".into(), json!(binding.uv_set));
    }
    if offset != [0.0; 2] {
        transform.insert("offset".into(), json!(offset));
    }
    if binding.transform.rotation != 0.0 {
        transform.insert("rotation".into(), json!(binding.transform.rotation));
    }
    let scale = binding.transform.scale.to_array();
    if scale != [1.0; 2] {
        transform.insert("scale".into(), json!(scale));
    }
    if !transform.is_empty() {
        builder.extend(TRANSFORM);
        info.insert(
            "extensions".into(),
            json!({TRANSFORM: Value::Object(transform)}),
        );
    }
    Ok(Some(info))
}

fn texture_coordinate(metadata: &MetadataMap) -> Option<u32> {
    match metadata.get("texCoord")? {
        MetadataValue::Uint(value) => u32::try_from(*value).ok(),
        MetadataValue::Int(value) => u32::try_from(*value).ok(),
        MetadataValue::Float(value)
            if (0.0..=f64::from(u32::MAX)).contains(value) && value.fract() == 0.0 =>
        {
            Some(*value as u32)
        }
        _ => None,
    }
}

fn folded_offset(transform: TextureTransform) -> Option<[f32; 2]> {
    if transform.pivot == Vec2::ZERO {
        return Some(transform.offset.to_array());
    }
    let (_, offset) = transform.to_affine2d();
    let offset = offset.map(|lane| lane as f32);
    offset.into_iter().all(f32::is_finite).then_some(offset)
}
