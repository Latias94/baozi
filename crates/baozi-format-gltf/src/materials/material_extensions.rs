use baozi_core::{
    AnisotropyFactors, ClearcoatFactors, DiffuseTransmissionFactors, IridescenceFactors, Material,
    MetadataMap, MetadataValue, PbrSpecularGlossiness, ShadingModel, SheenFactors, SpecularFactors,
    TextureRole, TransmissionFactors, VolumeFactors,
};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::schema::{Document, Extensions, extension};

use super::{
    RawTextureInfo, TextureTable, appearance_properties, check_color_factor, keep_metadata,
};

pub(super) const SPEC_GLOSS: &str = "KHR_materials_pbrSpecularGlossiness";
const METALLIC_ROUGHNESS_EXTENSIONS: &[&str] = &[
    "KHR_materials_ior",
    "KHR_materials_dispersion",
    "KHR_materials_clearcoat",
    "KHR_materials_sheen",
    "KHR_materials_specular",
    "KHR_materials_transmission",
    "KHR_materials_diffuse_transmission",
    "KHR_materials_volume",
    "KHR_materials_anisotropy",
    "KHR_materials_iridescence",
];

appearance_properties! {
    struct RawUnlit {}
    struct RawEmissiveStrength {
        emissive_strength: f32,
    }
    struct RawIor {
        ior: f32,
    }
    struct RawDispersion {
        dispersion: f32,
    }
    struct RawClearcoat {
        clearcoat_factor: f32,
        clearcoat_roughness_factor: f32,
        clearcoat_texture: RawTextureInfo,
        clearcoat_roughness_texture: RawTextureInfo,
        clearcoat_normal_texture: RawTextureInfo,
    }
    struct RawSheen {
        sheen_color_factor: [f64; 3],
        sheen_roughness_factor: f32,
        sheen_color_texture: RawTextureInfo,
        sheen_roughness_texture: RawTextureInfo,
    }
    struct RawSpecular {
        specular_factor: f32,
        specular_color_factor: [f32; 3],
        specular_texture: RawTextureInfo,
        specular_color_texture: RawTextureInfo,
    }
    struct RawTransmission {
        transmission_factor: f32,
        transmission_texture: RawTextureInfo,
    }
    struct RawDiffuseTransmission {
        diffuse_transmission_factor: f32,
        diffuse_transmission_color_factor: [f64; 3],
        diffuse_transmission_texture: RawTextureInfo,
        diffuse_transmission_color_texture: RawTextureInfo,
    }
    struct RawVolume {
        thickness_factor: f32,
        attenuation_distance: f32,
        attenuation_color: [f32; 3],
        thickness_texture: RawTextureInfo,
    }
    struct RawAnisotropy {
        anisotropy_strength: f32,
        anisotropy_rotation: f32,
        anisotropy_texture: RawTextureInfo,
    }
    struct RawIridescence {
        iridescence_factor: f32,
        iridescence_ior: f32,
        iridescence_thickness_minimum: f32,
        iridescence_thickness_maximum: f32,
        iridescence_texture: RawTextureInfo,
        iridescence_thickness_texture: RawTextureInfo,
    }
    struct RawSpecularGlossiness {
        diffuse_factor: [f32; 4],
        specular_factor: [f32; 3],
        glossiness_factor: f32,
        diffuse_texture: RawTextureInfo,
        specular_glossiness_texture: RawTextureInfo,
    }
}

pub(super) fn check_compatibility(
    extensions: Option<&Extensions>,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let Some(extensions) = extensions.filter(|extensions| extensions.contains_key(SPEC_GLOSS))
    else {
        return Ok(());
    };
    for &incompatible in METALLIC_ROUGHNESS_EXTENSIONS {
        if extensions.contains_key(incompatible) {
            let message = format!("glTF {SPEC_GLOSS} cannot be combined with {incompatible}");
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data(message));
            }
            ctx.warn(Diagnostic::warning("gltf-material-extension", message));
        }
    }
    Ok(())
}

pub(super) fn read_extensions(
    extensions: Option<&Extensions>,
    material: &mut Material,
    textures: &TextureTable<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    use TextureRole::*;

    let doc = textures.doc;
    let name = "KHR_materials_emissive_strength";
    if let Some(raw) = extension::<RawEmissiveStrength>(extensions, name)? {
        material.emissive_strength = raw.emissive_strength.unwrap_or(1.0);
        keep_metadata(&mut material.metadata, name, raw.metadata(doc)?);
    }
    if let Some(raw) = extension::<RawSpecularGlossiness>(extensions, SPEC_GLOSS)? {
        material.shading_model = ShadingModel::PbrSpecularGlossiness;
        material.pbr_specular_glossiness = Some(PbrSpecularGlossiness {
            diffuse: raw.diffuse_factor.unwrap_or([1.0; 4]),
            specular: raw.specular_factor.unwrap_or([1.0; 3]),
            glossiness: raw.glossiness_factor.unwrap_or(1.0),
        });
        textures.bind(
            material,
            Some((SPEC_GLOSS, raw.metadata(doc)?)),
            &[
                (Diffuse, raw.diffuse_texture.as_ref()),
                (SpecularGlossiness, raw.specular_glossiness_texture.as_ref()),
            ],
        )?;
    } else {
        read_metallic_roughness_extensions(extensions, material, textures, ctx)?;
    }
    let name = "KHR_materials_unlit";
    if let Some(raw) = extension::<RawUnlit>(extensions, name)? {
        material.shading_model = ShadingModel::Unlit;
        let details = raw.metadata(doc)?;
        if extensions.is_some_and(|extensions| extensions.contains_key("VRMC_materials_mtoon")) {
            material
                .metadata
                .insert(name.into(), MetadataValue::Map(details));
        } else {
            keep_metadata(&mut material.metadata, name, details);
        }
    }
    #[cfg(feature = "vrm")]
    read_mtoon(extensions, material, textures, ctx)?;
    Ok(())
}

fn read_metallic_roughness_extensions(
    extensions: Option<&Extensions>,
    material: &mut Material,
    textures: &TextureTable<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    use TextureRole::*;

    let doc = textures.doc;
    let name = "KHR_materials_ior";
    if let Some(raw) = extension::<RawIor>(extensions, name)? {
        let ior = raw.ior.unwrap_or(1.5);
        if ior != 0.0 && ior < 1.0 {
            return Err(ImportError::invalid_data(
                "glTF ior must be zero or at least one",
            ));
        }
        material.ior = Some(ior);
        keep_metadata(&mut material.metadata, name, raw.metadata(doc)?);
    }
    let name = "KHR_materials_dispersion";
    if let Some(raw) = extension::<RawDispersion>(extensions, name)? {
        let dispersion = raw.dispersion.unwrap_or_default();
        if !dispersion.is_finite() || dispersion < 0.0 {
            return Err(ImportError::invalid_data(
                "glTF dispersion must be finite and nonnegative",
            ));
        }
        material.dispersion = Some(dispersion);
        keep_metadata(&mut material.metadata, name, raw.metadata(doc)?);
    }
    let name = "KHR_materials_clearcoat";
    if let Some(raw) = extension::<RawClearcoat>(extensions, name)? {
        material.clearcoat = Some(ClearcoatFactors {
            factor: raw.clearcoat_factor.unwrap_or_default(),
            roughness: raw.clearcoat_roughness_factor.unwrap_or_default(),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[
                (Clearcoat, raw.clearcoat_texture.as_ref()),
                (ClearcoatRoughness, raw.clearcoat_roughness_texture.as_ref()),
                (ClearcoatNormal, raw.clearcoat_normal_texture.as_ref()),
            ],
        )?;
    }
    let name = "KHR_materials_sheen";
    if let Some(raw) = extension::<RawSheen>(extensions, name)? {
        let mut color = raw.sheen_color_factor.unwrap_or_default();
        check_color_factor(&color, "sheenColorFactor", ctx.mode())?;
        if color.iter().any(|&channel| channel > 1.0) {
            color = color.map(|channel| channel.min(1.0));
            ctx.warn(Diagnostic::warning(
                "gltf-sheen-color-range",
                "clamped glTF sheenColorFactor components above one",
            ));
        }
        material.sheen = Some(SheenFactors {
            color: color.map(|channel| channel as f32),
            roughness: raw.sheen_roughness_factor.unwrap_or_default(),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[
                (SheenColor, raw.sheen_color_texture.as_ref()),
                (SheenRoughness, raw.sheen_roughness_texture.as_ref()),
            ],
        )?;
    }
    let name = "KHR_materials_specular";
    if let Some(raw) = extension::<RawSpecular>(extensions, name)? {
        material.specular = Some(SpecularFactors {
            factor: raw.specular_factor.unwrap_or(1.0),
            color: raw.specular_color_factor.unwrap_or([1.0; 3]),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[
                (SpecularFactor, raw.specular_texture.as_ref()),
                (SpecularColor, raw.specular_color_texture.as_ref()),
            ],
        )?;
    }
    let name = "KHR_materials_transmission";
    if let Some(raw) = extension::<RawTransmission>(extensions, name)? {
        material.transmission = Some(TransmissionFactors {
            factor: raw.transmission_factor.unwrap_or_default(),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[(Transmission, raw.transmission_texture.as_ref())],
        )?;
    }
    let name = "KHR_materials_diffuse_transmission";
    if let Some(raw) = extension::<RawDiffuseTransmission>(extensions, name)? {
        let mut color = raw.diffuse_transmission_color_factor.unwrap_or([1.0; 3]);
        check_color_factor(&color, "diffuseTransmissionColorFactor", ctx.mode())?;
        if color.iter().any(|&channel| channel > 1.0) {
            color = color.map(|channel| channel.min(1.0));
            ctx.warn(Diagnostic::warning(
                "gltf-diffuse-transmission-color-range",
                "clamped glTF diffuseTransmissionColorFactor components above one",
            ));
        }
        material.diffuse_transmission = Some(DiffuseTransmissionFactors::new(
            raw.diffuse_transmission_factor.unwrap_or_default(),
            color.map(|channel| channel as f32),
        ));
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[
                (
                    DiffuseTransmission,
                    raw.diffuse_transmission_texture.as_ref(),
                ),
                (
                    DiffuseTransmissionColor,
                    raw.diffuse_transmission_color_texture.as_ref(),
                ),
            ],
        )?;
    }
    let name = "KHR_materials_volume";
    if let Some(raw) = extension::<RawVolume>(extensions, name)? {
        material.volume = Some(VolumeFactors {
            thickness: raw.thickness_factor.unwrap_or_default(),
            attenuation_distance: raw.attenuation_distance,
            attenuation_color: raw.attenuation_color.unwrap_or([1.0; 3]),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[(Thickness, raw.thickness_texture.as_ref())],
        )?;
    }
    let name = "KHR_materials_anisotropy";
    if let Some(raw) = extension::<RawAnisotropy>(extensions, name)? {
        material.anisotropy = Some(AnisotropyFactors {
            strength: raw.anisotropy_strength.unwrap_or_default(),
            rotation: raw.anisotropy_rotation.unwrap_or_default(),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[(Anisotropy, raw.anisotropy_texture.as_ref())],
        )?;
    }
    let name = "KHR_materials_iridescence";
    if let Some(raw) = extension::<RawIridescence>(extensions, name)? {
        let defaults = IridescenceFactors::default();
        material.iridescence = Some(IridescenceFactors {
            factor: raw.iridescence_factor.unwrap_or(defaults.factor),
            ior: raw.iridescence_ior.unwrap_or(defaults.ior),
            thickness_min: raw
                .iridescence_thickness_minimum
                .unwrap_or(defaults.thickness_min),
            thickness_max: raw
                .iridescence_thickness_maximum
                .unwrap_or(defaults.thickness_max),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[
                (Iridescence, raw.iridescence_texture.as_ref()),
                (
                    IridescenceThickness,
                    raw.iridescence_thickness_texture.as_ref(),
                ),
            ],
        )?;
    }
    Ok(())
}

#[cfg(feature = "vrm")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum RawOutlineWidthMode {
    None,
    WorldCoordinates,
    ScreenCoordinates,
}

#[cfg(feature = "vrm")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMtoon {
    spec_version: String,
    transparent_with_z_write: Option<bool>,
    #[serde(default, deserialize_with = "crate::integer::optional_signed")]
    render_queue_offset_number: Option<i32>,
    #[serde(default, deserialize_with = "crate::vrm::optional_f64_array")]
    shade_color_factor: Option<[f64; 3]>,
    shade_multiply_texture: Option<RawTextureInfo>,
    shading_shift_factor: Option<crate::vrm::FiniteF32>,
    shading_shift_texture: Option<RawTextureInfo>,
    #[serde(default, deserialize_with = "crate::vrm::optional_unit_f32")]
    shading_toony_factor: Option<f32>,
    #[serde(default, deserialize_with = "crate::vrm::optional_unit_f32")]
    gi_equalization_factor: Option<f32>,
    #[serde(default, deserialize_with = "crate::vrm::optional_f64_array")]
    matcap_factor: Option<[f64; 3]>,
    matcap_texture: Option<RawTextureInfo>,
    #[serde(default, deserialize_with = "crate::vrm::optional_f64_array")]
    parametric_rim_color_factor: Option<[f64; 3]>,
    #[serde(default, deserialize_with = "crate::vrm::optional_nonnegative_f32")]
    parametric_rim_fresnel_power_factor: Option<f32>,
    parametric_rim_lift_factor: Option<crate::vrm::FiniteF32>,
    rim_multiply_texture: Option<RawTextureInfo>,
    #[serde(default, deserialize_with = "crate::vrm::optional_unit_f32")]
    rim_lighting_mix_factor: Option<f32>,
    outline_width_mode: Option<RawOutlineWidthMode>,
    #[serde(default, deserialize_with = "crate::vrm::optional_nonnegative_f32")]
    outline_width_factor: Option<f32>,
    outline_width_multiply_texture: Option<RawTextureInfo>,
    #[serde(default, deserialize_with = "crate::vrm::optional_f64_array")]
    outline_color_factor: Option<[f64; 3]>,
    #[serde(default, deserialize_with = "crate::vrm::optional_unit_f32")]
    outline_lighting_mix_factor: Option<f32>,
    uv_animation_mask_texture: Option<RawTextureInfo>,
    uv_animation_scroll_x_speed_factor: Option<crate::vrm::FiniteF32>,
    uv_animation_scroll_y_speed_factor: Option<crate::vrm::FiniteF32>,
    uv_animation_rotation_speed_factor: Option<crate::vrm::FiniteF32>,
}

#[cfg(feature = "vrm")]
fn mtoon_rgb(
    raw: Option<[f64; 3]>,
    default: [f32; 3],
    field: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<[f32; 3], ImportError> {
    let Some(values) = raw else {
        return Ok(default);
    };
    if values.into_iter().all(|c| (0.0..=1.0).contains(&c)) {
        return Ok(values.map(|c| c as f32));
    }
    ctx.recover(
        "vrm.mtoon_color",
        format!("VRMC_materials_mtoon {field} channels must be in [0, 1]; clamped"),
        None,
    )?;
    Ok(values.map(|c| c.clamp(0.0, 1.0) as f32))
}

#[cfg(feature = "vrm")]
fn read_mtoon(
    extensions: Option<&Extensions>,
    material: &mut Material,
    textures: &TextureTable<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    use TextureRole::*;
    use baozi_core::{ToonFactors, ToonOutlineWidthMode};

    const NAME: &str = "VRMC_materials_mtoon";
    let Some((raw, metadata, mut scratch)) = crate::vrm::read_payload::<RawMtoon>(
        extensions,
        NAME,
        &textures.doc.registered_extensions,
        ctx,
    )?
    else {
        return Ok(());
    };
    crate::vrm::check_spec_version(NAME, &raw.spec_version)?;
    let mut toon = ToonFactors::default();
    toon.shade_color = mtoon_rgb(
        raw.shade_color_factor,
        toon.shade_color,
        "shadeColorFactor",
        ctx,
    )?;
    toon.shading_shift = raw.shading_shift_factor.map_or(0.0, |v| v.0);
    toon.shading_toony = raw.shading_toony_factor.unwrap_or(toon.shading_toony);
    if let Some(gi) = raw.gi_equalization_factor {
        toon.gi_equalization = gi;
    }
    toon.matcap_color = mtoon_rgb(raw.matcap_factor, toon.matcap_color, "matcapFactor", ctx)?;
    toon.rim_color = mtoon_rgb(
        raw.parametric_rim_color_factor,
        toon.rim_color,
        "parametricRimColorFactor",
        ctx,
    )?;
    toon.rim_fresnel_power = raw
        .parametric_rim_fresnel_power_factor
        .unwrap_or(toon.rim_fresnel_power);
    toon.rim_lift = raw.parametric_rim_lift_factor.map_or(0.0, |v| v.0);
    if let Some(mix) = raw.rim_lighting_mix_factor {
        toon.rim_lighting_mix = mix;
    }
    toon.outline_width_mode = match raw.outline_width_mode {
        None | Some(RawOutlineWidthMode::None) => ToonOutlineWidthMode::None,
        Some(RawOutlineWidthMode::WorldCoordinates) => ToonOutlineWidthMode::WorldCoordinates,
        Some(RawOutlineWidthMode::ScreenCoordinates) => ToonOutlineWidthMode::ScreenCoordinates,
    };
    toon.outline_width = raw.outline_width_factor.unwrap_or_default();
    toon.outline_color = mtoon_rgb(
        raw.outline_color_factor,
        toon.outline_color,
        "outlineColorFactor",
        ctx,
    )?;
    if let Some(mix) = raw.outline_lighting_mix_factor {
        toon.outline_lighting_mix = mix;
    }
    toon.transparent_with_z_write = raw.transparent_with_z_write.unwrap_or(false);
    if let Some(offset) = raw.render_queue_offset_number {
        let range = toon.render_queue_offset_range(material.alpha_mode);
        if !(-9..=9).contains(&offset) {
            return Err(ImportError::invalid_data(format!(
                "{NAME}: renderQueueOffsetNumber must be in [-9, 9]"
            )));
        }
        if range.contains(&offset) {
            toon.render_queue_offset = offset;
        } else {
            let clamped = offset.clamp(*range.start(), *range.end());
            ctx.recover(
                "vrm.mtoon_render_queue",
                format!(
                    "{NAME}: renderQueueOffsetNumber {offset} is outside valid range {range:?} for material alpha mode; clamped to {clamped}"
                ),
                None,
            )?;
            toon.render_queue_offset = clamped;
        }
    }
    toon.uv_animation_scroll_x = raw.uv_animation_scroll_x_speed_factor.map_or(0.0, |v| v.0);
    toon.uv_animation_scroll_y = raw.uv_animation_scroll_y_speed_factor.map_or(0.0, |v| v.0);
    toon.uv_animation_rotation = raw.uv_animation_rotation_speed_factor.map_or(0.0, |v| v.0);
    material.shading_model = ShadingModel::Toon;
    material.toon = Some(toon);
    textures.bind(
        material,
        Some((NAME, MetadataMap::new())),
        &[
            (ShadeColor, raw.shade_multiply_texture.as_ref()),
            (ShadingShift, raw.shading_shift_texture.as_ref()),
            (Matcap, raw.matcap_texture.as_ref()),
            (Rim, raw.rim_multiply_texture.as_ref()),
            (OutlineWidth, raw.outline_width_multiply_texture.as_ref()),
            (UvAnimationMask, raw.uv_animation_mask_texture.as_ref()),
        ],
    )?;
    scratch.retain_all_metadata();
    material.metadata.insert(NAME.into(), metadata);
    Ok(())
}
