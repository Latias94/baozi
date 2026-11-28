mod texture_extensions;

use baozi_core::{
    AlphaMode, AnisotropyFactors, BlendMode, ClearcoatFactors, ImageId, IridescenceFactors,
    Material, MaterialId, MetadataMap, MetadataValue, MipmapFilter, PbrMetallicRoughness,
    PbrSpecularGlossiness, Sampler, SamplerId, Scene, ShadingModel, SheenFactors, SpecularFactors,
    TexelFilter, Texture, TextureAddressMode, TextureBinding, TextureChannelSwizzle as Swizzle,
    TextureId, TextureRole, TextureTransform, TransmissionFactors, Vec2, VolumeFactors,
};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode, try_reserve};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::appearance::{selected, update_ids};
use crate::budget::DecodeBudget;
use crate::integer;
use crate::schema::{Document, Extensions, extension, id, item};
use texture_extensions::{ImageFormat, TextureSources};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawMaterial {
    name: Option<String>,
    pbr_metallic_roughness: Option<RawMetallicRoughness>,
    normal_texture: Option<RawTextureInfo>,
    occlusion_texture: Option<RawTextureInfo>,
    emissive_texture: Option<RawTextureInfo>,
    emissive_factor: Option<[f64; 3]>,
    alpha_mode: Option<RawAlphaMode>,
    alpha_cutoff: Option<f32>,
    double_sided: Option<bool>,
    extras: Option<Box<RawValue>>,
    extensions: Option<Extensions>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawSampler {
    name: Option<String>,
    #[serde(default, deserialize_with = "integer::optional")]
    mag_filter: Option<u32>,
    #[serde(default, deserialize_with = "integer::optional")]
    min_filter: Option<u32>,
    #[serde(default, deserialize_with = "integer::optional")]
    wrap_s: Option<u32>,
    #[serde(default, deserialize_with = "integer::optional")]
    wrap_t: Option<u32>,
    extras: Option<Box<RawValue>>,
    extensions: Option<Extensions>,
}

#[derive(Deserialize)]
pub(crate) struct RawTexture {
    name: Option<String>,
    #[serde(default, deserialize_with = "integer::optional")]
    sampler: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    source: Option<usize>,
    extras: Option<Box<RawValue>>,
    extensions: Option<Extensions>,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum RawAlphaMode {
    Opaque,
    Mask,
    Blend,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTextureInfo {
    #[serde(deserialize_with = "integer::deserialize")]
    index: usize,
    #[serde(default, deserialize_with = "integer::optional")]
    tex_coord: Option<u32>,
    scale: Option<f32>,
    strength: Option<f32>,
    extras: Option<Box<RawValue>>,
    extensions: Option<Extensions>,
}

macro_rules! appearance_properties {
    ($(struct $name:ident { $($(#[$attr:meta])* $field:ident: $ty:ty,)* })*) => {
        $(
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct $name {
                $($(#[$attr])* $field: Option<$ty>,)*
                extras: Option<Box<RawValue>>,
                extensions: Option<Extensions>,
            }

            impl $name {
                fn metadata(&self, doc: &Document) -> Result<MetadataMap, ImportError> {
                    doc.metadata(self.extras.as_deref(), self.extensions.as_ref())
                }
            }
        )*
    };
}

appearance_properties! {
    struct RawMetallicRoughness {
        base_color_factor: [f32; 4],
        metallic_factor: f32,
        roughness_factor: f32,
        base_color_texture: RawTextureInfo,
        metallic_roughness_texture: RawTextureInfo,
    }
    struct RawUnlit {}
    struct RawEmissiveStrength {
        emissive_strength: f32,
    }
    struct RawIor {
        ior: f32,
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
    struct RawTextureTransform {
        offset: [f32; 2],
        rotation: f32,
        scale: [f32; 2],
        #[serde(default, deserialize_with = "integer::optional")]
        tex_coord: u32,
    }
}

pub(crate) struct Appearance {
    pub(crate) material_ids: Vec<Option<MaterialId>>,
    pub(crate) texture_ids: Vec<Option<u32>>,
    image_checks: Vec<(usize, ImageFormat)>,
}

impl Appearance {
    pub(crate) fn validate_images(
        &mut self,
        scene: &mut Scene,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        texture_extensions::validate_images(scene, std::mem::take(&mut self.image_checks), ctx)
    }
}

pub(crate) fn read_appearance(
    doc: &Document,
    scene: &mut Scene,
    _budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Appearance, ImportError> {
    let materials = selected(
        doc.materials.len(),
        scene
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .flat_map(|primitive| {
                primitive
                    .material
                    .into_iter()
                    .chain(
                        primitive
                            .material_variants
                            .iter()
                            .map(|&(_, material)| material),
                    )
                    .map(MaterialId::index)
            }),
        "material",
    )?;
    try_reserve(
        &mut scene.materials,
        selected_count(&materials),
        "glTF materials",
    )?;
    let texture_table = TextureTable {
        doc,
        #[cfg(feature = "vrm")]
        budget: _budget,
    };
    let mut material_ids = Vec::new();
    try_reserve(&mut material_ids, materials.len(), "glTF material IDs")?;
    for (raw, &keep) in doc.materials.iter().zip(&materials) {
        if !keep {
            material_ids.push(None);
            continue;
        }
        ctx.check_cancelled()?;
        material_ids.push(Some(MaterialId(id(scene.materials.len())?)));
        scene
            .materials
            .push(read_material(raw, &texture_table, ctx)?);
    }
    let textures = selected(
        doc.textures.len(),
        scene
            .materials
            .iter()
            .flat_map(|material| &material.bindings)
            .map(|binding| binding.texture.index()),
        "texture",
    )?;
    try_reserve(
        &mut scene.textures,
        selected_count(&textures),
        "glTF textures",
    )?;
    let sources = TextureSources::new(doc);
    let mut image_checks = Vec::new();
    for (index, (raw, &keep)) in doc.textures.iter().zip(&textures).enumerate() {
        if !keep
            && (ctx.mode() != ImportMode::Strict || !texture_extensions::has_modern_source(raw))
        {
            continue;
        }
        ctx.check_cancelled()?;
        let (source, format) = sources.select(raw, index, ctx)?;
        if !keep {
            continue;
        }
        let mut texture = Texture::new(ImageId(id(source)?));
        texture.sampler = raw
            .sampler
            .map(|index| id(index).map(SamplerId))
            .transpose()?;
        texture.name = raw.name.clone();
        texture.metadata = doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
        if let Some(format) = format {
            texture_extensions::preserve_alternates(
                raw,
                format,
                &mut texture.metadata,
                &doc.registered_extensions,
                ctx,
            )?;
            if format == ImageFormat::CoreFallback {
                ctx.warn(Diagnostic::warning(
                    "gltf-texture-fallback",
                    format!("texture {index} uses its core PNG or JPEG fallback"),
                ));
            }
            try_reserve(&mut image_checks, 1, "glTF texture image checks")?;
            image_checks.push((scene.textures.len(), format));
        }
        scene.textures.push(texture);
    }
    let samplers = selected(
        doc.samplers.len(),
        scene
            .textures
            .iter()
            .filter_map(|texture| texture.sampler.map(|sampler| sampler.index())),
        "sampler",
    )?;
    try_reserve(
        &mut scene.samplers,
        selected_count(&samplers),
        "glTF samplers",
    )?;
    for (raw, &keep) in doc.samplers.iter().zip(&samplers) {
        if !keep {
            continue;
        }
        ctx.check_cancelled()?;
        scene.samplers.push(read_sampler(raw, doc)?);
    }
    ctx.check_cancelled()?;
    let texture_ids = update_ids(scene, &material_ids, &textures, &samplers)?;
    Ok(Appearance {
        material_ids,
        texture_ids,
        image_checks,
    })
}

fn selected_count(selected: &[bool]) -> usize {
    selected.iter().filter(|&&keep| keep).count()
}

fn read_sampler(raw: &RawSampler, doc: &Document) -> Result<Sampler, ImportError> {
    use TexelFilter::{Linear, Nearest};

    let magnification = match raw.mag_filter.unwrap_or(9729) {
        9728 => Nearest,
        9729 => Linear,
        value => return Err(invalid_sampler("magFilter", value)),
    };
    let (minification, mipmap) = match raw.min_filter.unwrap_or(9987) {
        9728 => (Nearest, MipmapFilter::None),
        9729 => (Linear, MipmapFilter::None),
        9984 => (Nearest, MipmapFilter::Nearest),
        9985 => (Linear, MipmapFilter::Nearest),
        9986 => (Nearest, MipmapFilter::Linear),
        9987 => (Linear, MipmapFilter::Linear),
        value => return Err(invalid_sampler("minFilter", value)),
    };
    let mut sampler = Sampler::default();
    sampler.name = raw.name.clone();
    sampler.minification = minification;
    sampler.magnification = magnification;
    sampler.mipmap = mipmap;
    sampler.address_u = read_wrap("wrapS", raw.wrap_s)?;
    sampler.address_v = read_wrap("wrapT", raw.wrap_t)?;
    sampler.metadata = doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
    Ok(sampler)
}

fn read_wrap(field: &str, value: Option<u32>) -> Result<TextureAddressMode, ImportError> {
    match value.unwrap_or(10497) {
        10497 => Ok(TextureAddressMode::Repeat),
        33071 => Ok(TextureAddressMode::ClampToEdge),
        33648 => Ok(TextureAddressMode::MirroredRepeat),
        value => Err(invalid_sampler(field, value)),
    }
}

fn invalid_sampler(field: &str, value: u32) -> ImportError {
    ImportError::invalid_data(format!("unsupported glTF sampler {field} value {value}"))
}

fn read_material(
    raw: &RawMaterial,
    textures: &TextureTable<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<Material, ImportError> {
    use TextureRole::*;

    let doc = textures.doc;
    let emissive = raw.emissive_factor.unwrap_or_default();
    check_color_factor(&emissive, "emissiveFactor", ctx.mode())?;
    if raw
        .alpha_cutoff
        .is_some_and(|cutoff| !cutoff.is_finite() || cutoff < 0.0)
    {
        return Err(ImportError::invalid_data(
            "glTF alphaCutoff must be finite and nonnegative",
        ));
    }
    let mut material = Material {
        name: raw.name.clone(),
        alpha_mode: match raw.alpha_mode {
            Some(RawAlphaMode::Mask) => AlphaMode::Mask {
                cutoff: raw.alpha_cutoff.unwrap_or(0.5),
            },
            Some(RawAlphaMode::Blend) => AlphaMode::Blend(BlendMode::Alpha),
            Some(RawAlphaMode::Opaque) | None => AlphaMode::Opaque,
        },
        double_sided: raw.double_sided.unwrap_or_default(),
        emissive: emissive.map(|channel| channel as f32),
        metadata: doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?,
        ..Material::default()
    };
    if let Some(pbr) = &raw.pbr_metallic_roughness {
        material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
            base_color: pbr.base_color_factor.unwrap_or([1.0; 4]),
            metallic: pbr.metallic_factor.unwrap_or(1.0),
            roughness: pbr.roughness_factor.unwrap_or(1.0),
        });
        textures.bind(
            &mut material,
            Some(("pbrMetallicRoughness", pbr.metadata(doc)?)),
            &[
                (BaseColor, pbr.base_color_texture.as_ref()),
                (MetallicRoughness, pbr.metallic_roughness_texture.as_ref()),
            ],
        )?;
    }
    textures.bind(
        &mut material,
        None,
        &[
            (Normal, raw.normal_texture.as_ref()),
            (Occlusion, raw.occlusion_texture.as_ref()),
            (Emissive, raw.emissive_texture.as_ref()),
        ],
    )?;
    read_extensions(raw.extensions.as_ref(), &mut material, textures, ctx)?;
    if material.pbr_metallic_roughness.is_none() && material.pbr_specular_glossiness.is_none() {
        material.pbr_metallic_roughness = Some(PbrMetallicRoughness::default());
    }
    Ok(material)
}

fn check_color_factor(color: &[f64; 3], field: &str, mode: ImportMode) -> Result<(), ImportError> {
    if mode == ImportMode::Strict && color.iter().any(|channel| !(0.0..=1.0).contains(channel)) {
        return Err(ImportError::invalid_data(format!(
            "glTF {field} components must be in [0, 1]"
        )));
    }
    Ok(())
}

fn read_extensions(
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
    let name = "KHR_materials_pbrSpecularGlossiness";
    if let Some(raw) = extension::<RawSpecularGlossiness>(extensions, name)? {
        material.shading_model = ShadingModel::PbrSpecularGlossiness;
        material.pbr_specular_glossiness = Some(PbrSpecularGlossiness {
            diffuse: raw.diffuse_factor.unwrap_or([1.0; 4]),
            specular: raw.specular_factor.unwrap_or([1.0; 3]),
            glossiness: raw.glossiness_factor.unwrap_or(1.0),
        });
        textures.bind(
            material,
            Some((name, raw.metadata(doc)?)),
            &[
                (Diffuse, raw.diffuse_texture.as_ref()),
                (SpecularGlossiness, raw.specular_glossiness_texture.as_ref()),
            ],
        )?;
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

#[cfg(feature = "vrm")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMtoon {
    spec_version: String,
    shade_color_factor: Option<[f32; 3]>,
    shade_multiply_texture: Option<RawTextureInfo>,
    shading_shift_factor: Option<f32>,
    shading_shift_texture: Option<RawTextureInfo>,
    shading_toony_factor: Option<f32>,
    matcap_factor: Option<[f32; 3]>,
    matcap_texture: Option<RawTextureInfo>,
    parametric_rim_color_factor: Option<[f32; 3]>,
    parametric_rim_fresnel_power_factor: Option<f32>,
    parametric_rim_lift_factor: Option<f32>,
    rim_multiply_texture: Option<RawTextureInfo>,
    outline_width_factor: Option<f32>,
    outline_width_multiply_texture: Option<RawTextureInfo>,
    outline_color_factor: Option<[f32; 3]>,
    uv_animation_mask_texture: Option<RawTextureInfo>,
    // Validate these factors at decode time because they stay in source metadata.
    #[serde(rename = "giEqualizationFactor")]
    _gi_equalization_factor: Option<crate::vrm::FiniteF32>,
    #[serde(rename = "rimLightingMixFactor")]
    _rim_lighting_mix_factor: Option<crate::vrm::FiniteF32>,
    #[serde(rename = "outlineLightingMixFactor")]
    _outline_lighting_mix_factor: Option<crate::vrm::FiniteF32>,
    #[serde(rename = "uvAnimationScrollXSpeedFactor")]
    _uv_animation_scroll_x_speed_factor: Option<crate::vrm::FiniteF32>,
    #[serde(rename = "uvAnimationScrollYSpeedFactor")]
    _uv_animation_scroll_y_speed_factor: Option<crate::vrm::FiniteF32>,
    #[serde(rename = "uvAnimationRotationSpeedFactor")]
    _uv_animation_rotation_speed_factor: Option<crate::vrm::FiniteF32>,
}

#[cfg(feature = "vrm")]
fn read_mtoon(
    extensions: Option<&Extensions>,
    material: &mut Material,
    textures: &TextureTable<'_>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    use TextureRole::*;
    use baozi_core::ToonFactors;

    const NAME: &str = "VRMC_materials_mtoon";
    let Some((raw, metadata)) = crate::vrm::read_payload::<RawMtoon>(
        extensions,
        NAME,
        &textures.doc.registered_extensions,
        textures.budget,
        ctx,
    )?
    else {
        return Ok(());
    };
    crate::vrm::check_spec_version(NAME, &raw.spec_version)?;
    let mut toon = ToonFactors::default();
    toon.shade_color = raw.shade_color_factor.unwrap_or(toon.shade_color);
    toon.shading_shift = raw.shading_shift_factor.unwrap_or_default();
    toon.shading_toony = raw.shading_toony_factor.unwrap_or(toon.shading_toony);
    toon.matcap_color = raw.matcap_factor.unwrap_or(toon.matcap_color);
    toon.rim_color = raw.parametric_rim_color_factor.unwrap_or(toon.rim_color);
    toon.rim_fresnel_power = raw.parametric_rim_fresnel_power_factor.unwrap_or(5.0);
    toon.rim_lift = raw.parametric_rim_lift_factor.unwrap_or_default();
    toon.outline_width = raw.outline_width_factor.unwrap_or_default();
    toon.outline_color = raw.outline_color_factor.unwrap_or(toon.outline_color);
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
    material.metadata.insert(NAME.into(), metadata);
    Ok(())
}

struct TextureTable<'a> {
    doc: &'a Document,
    #[cfg(feature = "vrm")]
    budget: &'a DecodeBudget,
}

impl TextureTable<'_> {
    fn bind(
        &self,
        material: &mut Material,
        mut group: Option<(&str, MetadataMap)>,
        slots: &[(TextureRole, Option<&RawTextureInfo>)],
    ) -> Result<(), ImportError> {
        let owner = match &mut group {
            Some((_, metadata)) => metadata,
            None => &mut material.metadata,
        };
        let count = slots.iter().filter(|(_, info)| info.is_some()).count();
        try_reserve(&mut material.bindings, count, "glTF texture bindings")?;
        for &(role, info) in slots {
            let Some(info) = info else { continue };
            item(&self.doc.textures, info.index, "texture")?;
            let texture = TextureId(id(info.index)?);
            let (key, swizzle) = binding_layout(role)?;
            let mut binding = TextureBinding::new(role, texture);
            if let Some(swizzle) = swizzle {
                binding.swizzle = swizzle;
            }
            let mut details = self
                .doc
                .metadata(info.extras.as_deref(), info.extensions.as_ref())?;
            binding.uv_set = info.tex_coord.unwrap_or_default();
            let name = "KHR_texture_transform";
            if let Some(raw) = extension::<RawTextureTransform>(info.extensions.as_ref(), name)? {
                binding.uv_set = raw.tex_coord.unwrap_or(binding.uv_set);
                keep_metadata(&mut details, name, raw.metadata(self.doc)?);
                binding.transform = TextureTransform {
                    offset: raw.offset.map_or(Vec2::ZERO, Vec2::from),
                    rotation: raw.rotation.unwrap_or_default(),
                    scale: raw.scale.map_or(Vec2::ONE, Vec2::from),
                    pivot: Vec2::ZERO,
                };
            }
            let strength = match role {
                TextureRole::Normal | TextureRole::ClearcoatNormal | TextureRole::ShadingShift => {
                    info.scale
                }
                TextureRole::Occlusion => info.strength,
                _ => None,
            };
            if let Some(strength) = strength {
                binding.strength = strength;
            }
            material.bindings.push(binding);
            keep_metadata(owner, key, details);
        }
        if let Some((name, metadata)) = group {
            keep_metadata(&mut material.metadata, name, metadata);
        }
        Ok(())
    }
}

fn binding_layout(role: TextureRole) -> Result<(&'static str, Option<Swizzle>), ImportError> {
    use TextureRole::*;

    Ok(match role {
        BaseColor => ("baseColorTexture", None),
        MetallicRoughness => ("metallicRoughnessTexture", None),
        Normal => ("normalTexture", None),
        Occlusion => ("occlusionTexture", None),
        Emissive => ("emissiveTexture", None),
        Clearcoat => ("clearcoatTexture", None),
        ClearcoatRoughness => ("clearcoatRoughnessTexture", Some(Swizzle::GREEN)),
        ClearcoatNormal => ("clearcoatNormalTexture", None),
        SheenColor => ("sheenColorTexture", None),
        SheenRoughness => ("sheenRoughnessTexture", Some(Swizzle::ALPHA)),
        SpecularFactor => ("specularTexture", Some(Swizzle::ALPHA)),
        SpecularColor => ("specularColorTexture", None),
        Transmission => ("transmissionTexture", None),
        Thickness => ("thicknessTexture", Some(Swizzle::GREEN)),
        Anisotropy => ("anisotropyTexture", None),
        Iridescence => ("iridescenceTexture", None),
        IridescenceThickness => ("iridescenceThicknessTexture", Some(Swizzle::GREEN)),
        Diffuse => ("diffuseTexture", None),
        SpecularGlossiness => ("specularGlossinessTexture", None),
        ShadeColor => ("shadeMultiplyTexture", None),
        ShadingShift => ("shadingShiftTexture", None),
        Matcap => ("matcapTexture", None),
        Rim => ("rimMultiplyTexture", None),
        OutlineWidth => ("outlineWidthMultiplyTexture", Some(Swizzle::GREEN)),
        UvAnimationMask => ("uvAnimationMaskTexture", Some(Swizzle::BLUE)),
        _ => return Err(ImportError::invalid_data("unsupported glTF texture role")),
    })
}

fn keep_metadata(target: &mut MetadataMap, key: &str, metadata: MetadataMap) {
    if !metadata.is_empty() {
        target.insert(key.to_owned(), MetadataValue::Map(metadata));
    }
}
