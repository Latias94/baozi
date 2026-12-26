use std::collections::{BTreeMap, HashMap};

use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, Material, MetadataMap, MetadataValue,
    PbrMetallicRoughness, ShadingModel, TextureBinding, TextureChannelSwizzle as Swizzle,
    TextureId, TextureRole, TextureTransform, ToonFactors, ToonOutlineWidthMode, Vec2,
};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode, util::alloc::try_reserve};
use serde::{Deserialize, Deserializer, de};
use serde_json::value::RawValue;

use crate::{integer, schema::Document};

#[derive(Deserialize)]
struct RawV0RootMaterials<'a> {
    #[serde(borrow, default, rename = "materialProperties")]
    material_properties: Option<Vec<&'a RawValue>>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawV0MaterialProperty {
    // Deserialized to validate JSON string type against vrm.material.schema.json.
    #[allow(dead_code)]
    pub(crate) name: Option<String>,
    pub(crate) shader: Option<String>,
    #[serde(default, deserialize_with = "integer::optional_signed")]
    pub(crate) render_queue: Option<i32>,
    #[serde(default)]
    pub(crate) float_properties: Option<HashMap<String, f32>>,
    #[serde(default)]
    pub(crate) vector_properties: Option<HashMap<String, Vec<f32>>>,
    #[serde(default)]
    texture_properties: Option<BTreeMap<String, RawTextureIndex>>,
}

struct RawTextureIndex(Option<TextureId>);

impl<'de> Deserialize<'de> for RawTextureIndex {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let token = <&RawValue>::deserialize(input)?.get();
        let magnitude = token.strip_prefix('-').unwrap_or(token);
        let integer::Integer(index) = serde_json::from_str::<integer::Integer<u32>>(magnitude)
            .map_err(|error| de::Error::custom(format!("VRM texture index: {error}")))?;
        match (token.starts_with('-'), index) {
            (true, 1) => Ok(Self(None)),
            (true, 2..) => Err(de::Error::custom(
                "VRM texture index must be nonnegative or -1",
            )),
            _ => Ok(Self(Some(TextureId(index)))),
        }
    }
}

pub(crate) fn load(
    doc: &Document,
    ctx: &mut ImportContext<'_>,
) -> Result<Vec<RawV0MaterialProperty>, ImportError> {
    if super::v0::has_v1_avatar(doc) {
        return Ok(Vec::new());
    }
    let Some(raw) = doc
        .extensions
        .as_ref()
        .and_then(|exts| exts.get(super::v0::NAME))
    else {
        return Ok(Vec::new());
    };
    let parsed: RawV0RootMaterials<'_> = match serde_json::from_str(raw.get()) {
        Ok(parsed) => parsed,
        Err(error) => {
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(format!(
                    "VRM materialProperties: {error}"
                )));
            }
            ctx.warn(Diagnostic::error(
                "gltf-vrm0-material",
                format!("ignored malformed VRM 0.x materialProperties: {error}"),
            ));
            return Ok(Vec::new());
        }
    };
    let props = parsed.material_properties.unwrap_or_default();
    if props.len() > doc.materials.len() {
        let message = format!(
            "VRM 0.x materialProperties count ({}) exceeds glTF materials count ({})",
            props.len(),
            doc.materials.len()
        );
        if ctx.mode() == ImportMode::Strict {
            return Err(ImportError::invalid_data(message));
        }
        ctx.warn(Diagnostic::warning("gltf-vrm0-material", message));
    }
    let mut materials = Vec::new();
    try_reserve(&mut materials, props.len(), "VRM 0.x materialProperties")?;
    for (index, raw) in props.into_iter().enumerate() {
        ctx.check_cancelled()?;
        let material = serde_json::from_str::<RawV0MaterialProperty>(raw.get())
            .map_err(|error| error.to_string())
            .and_then(|material| {
                for (name, &RawTextureIndex(texture)) in
                    material.texture_properties.iter().flatten()
                {
                    if let Some(index) = texture.map(TextureId::index)
                        && index >= doc.textures.len()
                    {
                        return Err(format!("{name} texture index {index} is out of range"));
                    }
                }
                Ok(material)
            });
        materials.push(match material {
            Ok(material) => material,
            Err(error) => {
                let message = format!("VRM 0.x materialProperties[{index}]: {error}");
                if ctx.mode() == ImportMode::Strict {
                    return Err(ImportError::invalid_data(message));
                }
                ctx.warn(Diagnostic::error("gltf-vrm0-material", message));
                // Keep this slot aligned with the glTF material table.
                RawV0MaterialProperty::default()
            }
        });
    }
    Ok(materials)
}

pub(crate) fn apply(
    props: &RawV0MaterialProperty,
    material: &mut Material,
) -> Result<(), ImportError> {
    let Some(shader) = props.shader.as_deref() else {
        return Ok(());
    };
    match shader {
        "VRM_USE_GLTFSHADER" => return Ok(()),
        "VRM/UnlitTexture" => {
            material.shading_model = ShadingModel::Unlit;
            material.alpha_mode = AlphaMode::Opaque;
            return apply_unlit_textures(props, material);
        }
        "VRM/UnlitCutout" => {
            material.shading_model = ShadingModel::Unlit;
            let cutoff = float_prop(props, "_Cutoff").unwrap_or(0.5).max(0.0);
            material.alpha_mode = AlphaMode::Mask { cutoff };
            return apply_unlit_textures(props, material);
        }
        "VRM/UnlitTransparent" => {
            material.shading_model = ShadingModel::Unlit;
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
            return apply_unlit_textures(props, material);
        }
        "VRM/UnlitTransparentZWrite" => {
            material.shading_model = ShadingModel::Unlit;
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
            material.metadata.insert(
                "vrm0_transparent_with_z_write".into(),
                MetadataValue::Bool(true),
            );
            return apply_unlit_textures(props, material);
        }
        "VRM/MToon" => {}
        _ => return Ok(()),
    }

    let mut mtoon_meta = MetadataMap::new();
    mtoon_meta.insert("specVersion".into(), MetadataValue::String("1.0".into()));
    let mut transparent_with_z_write = false;

    if let Some(blend) = float_prop(props, "_BlendMode") {
        match blend.round() as i32 {
            0 => material.alpha_mode = AlphaMode::Opaque,
            1 => {
                let cutoff = float_prop(props, "_Cutoff").unwrap_or(0.5).max(0.0);
                material.alpha_mode = AlphaMode::Mask { cutoff };
            }
            2 => material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha),
            3 => {
                material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
                transparent_with_z_write = true;
                mtoon_meta.insert("transparentWithZWrite".into(), MetadataValue::Bool(true));
            }
            _ => {}
        }
    }
    if let Some(cull) = float_prop(props, "_CullMode") {
        match cull.round() as i32 {
            0 => material.double_sided = true,
            2 => material.double_sided = false,
            _ => {}
        }
    }
    if let Some(color) = vec4_prop(props, "_Color")
        && color.iter().all(|c| c.is_finite() && *c >= 0.0)
    {
        let clamped = color.map(|c| c.min(1.0));
        let pbr = material
            .pbr_metallic_roughness
            .get_or_insert(PbrMetallicRoughness {
                base_color: clamped,
                metallic: 0.0,
                roughness: 1.0,
            });
        pbr.base_color = clamped;
    }
    if let Some(emissive) = vec3_prop(props, "_EmissionColor")
        && emissive.iter().all(|c| c.is_finite() && *c >= 0.0)
    {
        let peak = emissive.into_iter().fold(0.0f32, f32::max);
        if peak > 1.0 {
            material.emissive = emissive.map(|c| (c / peak).clamp(0.0, 1.0));
            material.emissive_strength = peak;
        } else {
            material.emissive = emissive;
        }
    }

    let mut toon = ToonFactors::default();
    toon.transparent_with_z_write = transparent_with_z_write;
    if let Some(shade) = vec3_prop(props, "_ShadeColor")
        && shade.iter().all(|c| c.is_finite() && *c >= 0.0)
    {
        toon.shade_color = shade;
    }
    if let Some(shift) = float_prop(props, "_ShadeShift") {
        toon.shading_shift = shift;
    }
    if let Some(toony) = float_prop(props, "_ShadeToony") {
        toon.shading_toony = toony.clamp(0.0, 1.0);
    }
    if let Some(rim) = vec3_prop(props, "_RimColor")
        && rim.iter().all(|c| c.is_finite() && *c >= 0.0)
    {
        toon.rim_color = rim;
    }
    if let Some(power) = float_prop(props, "_RimFresnelPower") {
        toon.rim_fresnel_power = power.max(0.0);
    }
    if let Some(lift) = float_prop(props, "_RimLift") {
        toon.rim_lift = lift;
    }
    if let Some(outline_color) = vec3_prop(props, "_OutlineColor")
        && outline_color.iter().all(|c| c.is_finite() && *c >= 0.0)
    {
        toon.outline_color = outline_color;
    }
    let outline_mode = float_prop(props, "_OutlineWidthMode")
        .map(|v| v.round() as i32)
        .unwrap_or(0);
    let (typed_mode, mode_name) = match outline_mode {
        1 => (ToonOutlineWidthMode::WorldCoordinates, "worldCoordinates"),
        2 => (ToonOutlineWidthMode::ScreenCoordinates, "screenCoordinates"),
        _ => (ToonOutlineWidthMode::None, "none"),
    };
    toon.outline_width_mode = typed_mode;
    mtoon_meta.insert(
        "outlineWidthMode".into(),
        MetadataValue::String(mode_name.into()),
    );
    if outline_mode != 0
        && let Some(width) = float_prop(props, "_OutlineWidth")
    {
        toon.outline_width = (width * 0.01).max(0.0);
    }
    if let Some(indirect) = float_prop(props, "_IndirectLightIntensity") {
        let value = (1.0 - indirect).clamp(0.0, 1.0);
        toon.gi_equalization = value;
        mtoon_meta.insert(
            "giEqualizationFactor".into(),
            MetadataValue::Float(f64::from(value)),
        );
    }
    if let Some(mix) = float_prop(props, "_RimLightingMix") {
        let value = mix.clamp(0.0, 1.0);
        toon.rim_lighting_mix = value;
        mtoon_meta.insert(
            "rimLightingMixFactor".into(),
            MetadataValue::Float(f64::from(value)),
        );
    }
    if let Some(mix) = float_prop(props, "_OutlineLightingMix") {
        let value = mix.clamp(0.0, 1.0);
        toon.outline_lighting_mix = value;
        mtoon_meta.insert(
            "outlineLightingMixFactor".into(),
            MetadataValue::Float(f64::from(value)),
        );
    }
    if let Some(x) = float_prop(props, "_UvAnimScrollX") {
        toon.uv_animation_scroll_x = x;
        mtoon_meta.insert(
            "uvAnimationScrollXSpeedFactor".into(),
            MetadataValue::Float(f64::from(x)),
        );
    }
    if let Some(y) = float_prop(props, "_UvAnimScrollY") {
        toon.uv_animation_scroll_y = -y;
        mtoon_meta.insert(
            "uvAnimationScrollYSpeedFactor".into(),
            MetadataValue::Float(f64::from(-y)),
        );
    }
    if let Some(rot) = float_prop(props, "_UvAnimRotation") {
        toon.uv_animation_rotation = rot;
        mtoon_meta.insert(
            "uvAnimationRotationSpeedFactor".into(),
            MetadataValue::Float(f64::from(rot)),
        );
    }
    if let Some(queue) = props.render_queue
        && matches!(material.alpha_mode, AlphaMode::Blend(_))
    {
        let base: i64 = if transparent_with_z_write { 2501 } else { 3000 };
        let range = toon.render_queue_offset_range(material.alpha_mode);
        let offset = (i64::from(queue) - base)
            .clamp(i64::from(*range.start()), i64::from(*range.end())) as i32;
        toon.render_queue_offset = offset;
        if offset != 0 {
            mtoon_meta.insert(
                "renderQueueOffsetNumber".into(),
                MetadataValue::Int(i64::from(offset)),
            );
        }
    }

    material.shading_model = ShadingModel::Toon;
    material.toon = Some(toon);
    material.metadata.insert(
        "VRMC_materials_mtoon".into(),
        MetadataValue::Map(mtoon_meta),
    );

    let uv_transform = main_tex_transform(props);
    let bump_scale = float_prop(props, "_BumpScale")
        .filter(|v| *v >= 0.0)
        .unwrap_or(1.0);
    for (prop, role, color, swizzle, strength, apply_uv) in [
        (
            "_MainTex",
            TextureRole::BaseColor,
            ColorInterpretation::SrgbColor,
            Swizzle::RGBA,
            1.0,
            true,
        ),
        (
            "_BumpMap",
            TextureRole::Normal,
            ColorInterpretation::Data,
            Swizzle::RGB,
            bump_scale,
            true,
        ),
        (
            "_EmissionMap",
            TextureRole::Emissive,
            ColorInterpretation::SrgbColor,
            Swizzle::RGB,
            1.0,
            true,
        ),
        (
            "_ShadeTexture",
            TextureRole::ShadeColor,
            ColorInterpretation::SrgbColor,
            Swizzle::RGB,
            1.0,
            true,
        ),
        (
            "_SphereAdd",
            TextureRole::Matcap,
            ColorInterpretation::SrgbColor,
            Swizzle::RGB,
            1.0,
            false,
        ),
        (
            "_RimTexture",
            TextureRole::Rim,
            ColorInterpretation::SrgbColor,
            Swizzle::RGB,
            1.0,
            true,
        ),
        (
            "_OutlineWidthTexture",
            TextureRole::OutlineWidth,
            ColorInterpretation::Data,
            Swizzle::GREEN,
            1.0,
            true,
        ),
        (
            "_UvAnimMaskTexture",
            TextureRole::UvAnimationMask,
            ColorInterpretation::Data,
            Swizzle::BLUE,
            1.0,
            true,
        ),
    ] {
        bind_texture(
            props,
            prop,
            role,
            color,
            swizzle,
            strength,
            apply_uv.then_some(uv_transform).flatten(),
            material,
        )?;
    }
    if let Some(transform) = uv_transform {
        for binding in &mut material.bindings {
            if binding.transform == TextureTransform::IDENTITY
                && !matches!(binding.role, TextureRole::Matcap)
            {
                binding.transform = transform;
            }
        }
    }
    Ok(())
}

fn apply_unlit_textures(
    props: &RawV0MaterialProperty,
    material: &mut Material,
) -> Result<(), ImportError> {
    let uv_transform = main_tex_transform(props);
    bind_texture(
        props,
        "_MainTex",
        TextureRole::BaseColor,
        ColorInterpretation::SrgbColor,
        Swizzle::RGBA,
        1.0,
        uv_transform,
        material,
    )
}

#[allow(clippy::too_many_arguments)]
fn bind_texture(
    props: &RawV0MaterialProperty,
    name: &str,
    role: TextureRole,
    color: ColorInterpretation,
    swizzle: Swizzle,
    strength: f32,
    transform: Option<TextureTransform>,
    material: &mut Material,
) -> Result<(), ImportError> {
    let Some(texture) = props
        .texture_properties
        .as_ref()
        .and_then(|map| map.get(name))
        .and_then(|index| index.0)
    else {
        return Ok(());
    };
    let mut binding = TextureBinding::new(role, texture);
    binding.color_interpretation = color;
    binding.swizzle = swizzle;
    binding.strength = strength;
    if let Some(transform) = transform {
        binding.transform = transform;
    }
    match material
        .bindings
        .iter_mut()
        .find(|binding| binding.role == role)
    {
        Some(core_binding) if role == TextureRole::BaseColor => *core_binding = binding,
        Some(_) => {}
        None => {
            try_reserve(&mut material.bindings, 1, "VRM texture bindings")?;
            material.bindings.push(binding);
        }
    }
    Ok(())
}

fn float_prop(props: &RawV0MaterialProperty, name: &str) -> Option<f32> {
    props
        .float_properties
        .as_ref()
        .and_then(|map| map.get(name).copied())
        .filter(|v| v.is_finite())
}

fn vec3_prop(props: &RawV0MaterialProperty, name: &str) -> Option<[f32; 3]> {
    let values = props.vector_properties.as_ref()?.get(name)?;
    if values.len() < 3 {
        return None;
    }
    let arr = [values[0], values[1], values[2]];
    arr.iter().all(|v| v.is_finite()).then_some(arr)
}

fn vec4_prop(props: &RawV0MaterialProperty, name: &str) -> Option<[f32; 4]> {
    let values = props.vector_properties.as_ref()?.get(name)?;
    if values.len() < 4 {
        return None;
    }
    let arr = [values[0], values[1], values[2], values[3]];
    arr.iter().all(|v| v.is_finite()).then_some(arr)
}

fn main_tex_transform(props: &RawV0MaterialProperty) -> Option<TextureTransform> {
    let [ox, oy, sx, sy] = vec4_prop(props, "_MainTex")?;
    if [ox, oy, sx, sy] == [0.0, 0.0, 1.0, 1.0] {
        return None;
    }
    let offset = Vec2::new(ox, 1.0 - oy - sy);
    let scale = Vec2::new(sx, sy);
    (offset.is_finite() && scale.is_finite()).then_some(TextureTransform {
        offset,
        rotation: 0.0,
        scale,
        pivot: Vec2::ZERO,
    })
}
