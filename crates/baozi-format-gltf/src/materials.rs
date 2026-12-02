//! Project glTF metallic-roughness materials and KHR material extensions.
//! Follow primitive and variant bindings to retain appearance resources, then
//! remap source IDs once texture, sampler, and image policy decisions are known.

mod material_extensions;
mod texture_extensions;

use baozi_core::{
    AlphaMode, BlendMode, ImageId, Material, MaterialId, MetadataMap, MetadataValue, MipmapFilter,
    PbrMetallicRoughness, Sampler, SamplerId, Scene, TexelFilter, Texture, TextureAddressMode,
    TextureBinding, TextureChannelSwizzle as Swizzle, TextureId, TextureRole, TextureTransform,
    Vec2,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{
    AssetPath, Diagnostic, ImageLoadPolicy, ImportContext, ImportError, ImportMode,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::appearance::{selected, update_ids};
use crate::budget::DecodeBudget;
use crate::integer;
use crate::schema::{Document, Extensions, extension, id, item};
use texture_extensions::{ImageFormat, TextureSources};

const POINTER_TEXTURE_STRENGTHS: [(&str, TextureRole); 3] = [
    ("/normalTexture", TextureRole::Normal),
    ("/occlusionTexture", TextureRole::Occlusion),
    (
        "/extensions/KHR_materials_clearcoat/clearcoatNormalTexture",
        TextureRole::ClearcoatNormal,
    ),
];
type TextureStrengthSlots = [bool; POINTER_TEXTURE_STRENGTHS.len()];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawMaterial {
    pub(crate) name: Option<String>,
    pbr_metallic_roughness: Option<RawMetallicRoughness>,
    normal_texture: Option<RawTextureInfo>,
    occlusion_texture: Option<RawTextureInfo>,
    emissive_texture: Option<RawTextureInfo>,
    emissive_factor: Option<[f64; 3]>,
    alpha_mode: Option<RawAlphaMode>,
    alpha_cutoff: Option<f32>,
    double_sided: Option<bool>,
    extras: Option<Box<RawValue>>,
    pub(crate) extensions: Option<Extensions>,
}

impl RawMaterial {
    pub(crate) fn has_pointer_parent(&self, path: &str) -> bool {
        match path {
            "/pbrMetallicRoughness" => self.pbr_metallic_roughness.is_some(),
            "/extensions/KHR_materials_emissive_strength" => {
                self.extensions.as_ref().is_some_and(|extensions| {
                    extensions.contains_key("KHR_materials_emissive_strength")
                })
            }
            _ => true,
        }
    }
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
    pub(crate) extensions: Option<Extensions>,
}

#[derive(Deserialize)]
pub(crate) struct RawTexture {
    name: Option<String>,
    #[serde(default, deserialize_with = "integer::optional")]
    sampler: Option<usize>,
    #[serde(default, deserialize_with = "integer::optional")]
    pub(crate) source: Option<usize>,
    extras: Option<Box<RawValue>>,
    pub(crate) extensions: Option<Extensions>,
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
    pub(crate) extensions: Option<Extensions>,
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

use appearance_properties;

appearance_properties! {
    struct RawMetallicRoughness {
        base_color_factor: [f32; 4],
        metallic_factor: f32,
        roughness_factor: f32,
        base_color_texture: RawTextureInfo,
        metallic_roughness_texture: RawTextureInfo,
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
    skipped_texture_strengths: Vec<TextureStrengthSlots>,
}

impl Appearance {
    pub(crate) fn skips_texture_pointer(
        &self,
        material: MaterialId,
        parent: &str,
        authored_transform: bool,
    ) -> bool {
        self.skipped_texture_strengths
            .get(material.index())
            .is_some_and(|strengths| {
                authored_transform
                    || POINTER_TEXTURE_STRENGTHS
                        .iter()
                        .zip(strengths)
                        .any(|((path, _), &present)| present && *path == parent)
            })
    }

    pub(crate) fn validate_images(
        &mut self,
        scene: &mut Scene,
        paths: &[Option<AssetPath>],
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        texture_extensions::validate_images(
            scene,
            std::mem::take(&mut self.image_checks),
            paths,
            ctx,
        )
    }
}

pub(crate) fn read_appearance(
    doc: &Document,
    scene: &mut Scene,
    budget: &DecodeBudget,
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
    let texture_table = TextureTable { doc };
    #[cfg(feature = "vrm")]
    let v0_materials = crate::vrm::v0_materials::load(doc, ctx)?;
    let mut material_ids = Vec::new();
    try_reserve(&mut material_ids, materials.len(), "glTF material IDs")?;
    for (index, (raw, &keep)) in doc.materials.iter().zip(&materials).enumerate() {
        ctx.check_cancelled()?;
        // Workflow incompatibilities are document-level even when the active
        // scene never instantiates the material.
        material_extensions::check_compatibility(raw.extensions.as_ref(), ctx)?;
        if !keep {
            material_ids.push(None);
            continue;
        }
        material_ids.push(Some(MaterialId(id(scene.materials.len())?)));
        #[cfg_attr(not(feature = "vrm"), allow(unused_mut))]
        let mut material = read_material(index, raw, &texture_table, ctx)?;
        #[cfg(feature = "vrm")]
        if let Some(props) = v0_materials.get(index) {
            crate::vrm::v0_materials::apply(props, &mut material)?;
        }
        scene.materials.push(material);
    }
    let mut textures = selected(
        doc.textures.len(),
        scene
            .materials
            .iter()
            .flat_map(|material| &material.bindings)
            .map(|binding| binding.texture.index()),
        "texture",
    )?;
    let keep_images = ctx.image_load_policy() != ImageLoadPolicy::Skip;
    if keep_images {
        try_reserve(
            &mut scene.textures,
            selected_count(&textures),
            "glTF textures",
        )?;
    }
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
        if !keep || !keep_images {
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
    let mut skipped_texture_strengths = Vec::new();
    if !keep_images {
        textures.fill(false);
        let project_pointers = !doc.animations.is_empty();
        if project_pointers {
            skipped_texture_strengths =
                budget.array(scene.materials.len(), "glTF skipped texture pointer slots")?;
        }
        for material in &mut scene.materials {
            ctx.check_cancelled()?;
            // Preserve which strength slots were addressable so animation
            // can distinguish a policy-skipped binding from a missing target.
            if project_pointers {
                skipped_texture_strengths.push(
                    POINTER_TEXTURE_STRENGTHS
                        .map(|(_, role)| material.bindings_for(role).count() == 1),
                );
            }
            material.bindings.clear();
        }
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
        skipped_texture_strengths,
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
    index: usize,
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
    let mut material = Material::default();
    material.name = raw.name.clone();
    material.alpha_mode = match raw.alpha_mode {
        Some(RawAlphaMode::Mask) => AlphaMode::Mask {
            cutoff: raw.alpha_cutoff.unwrap_or(0.5),
        },
        Some(RawAlphaMode::Blend) => AlphaMode::Blend(BlendMode::Alpha),
        Some(RawAlphaMode::Opaque) | None => AlphaMode::Opaque,
    };
    material.double_sided = raw.double_sided.unwrap_or_default();
    material.emissive = emissive.map(|channel| channel as f32);
    material.source_index = crate::provenance::index(index)?;
    material.metadata = doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
    if let Some(packet) = doc.xmp.resolve(raw.extensions.as_ref(), ctx)? {
        material.metadata.insert(crate::xmp::NAME.into(), packet);
    }
    if let Some(pbr) = &raw.pbr_metallic_roughness {
        let mut metadata = pbr.metadata(doc)?;
        // Keep omitted core factors distinct from explicitly authored defaults
        // when metallic-roughness accompanies the legacy specular-glossiness workflow.
        if raw
            .extensions
            .as_ref()
            .is_some_and(|extensions| extensions.contains_key(material_extensions::SPEC_GLOSS))
        {
            let authored = u64::from(pbr.base_color_factor.is_some())
                | (u64::from(pbr.metallic_factor.is_some()) << 1)
                | (u64::from(pbr.roughness_factor.is_some()) << 2);
            if authored != 0b111 {
                metadata.insert("gltf.authoredFactors".into(), MetadataValue::Uint(authored));
            }
        }
        material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
            base_color: pbr.base_color_factor.unwrap_or([1.0; 4]),
            metallic: pbr.metallic_factor.unwrap_or(1.0),
            roughness: pbr.roughness_factor.unwrap_or(1.0),
        });
        textures.bind(
            &mut material,
            Some(("pbrMetallicRoughness", metadata)),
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
    material_extensions::read_extensions(raw.extensions.as_ref(), &mut material, textures, ctx)?;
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

struct TextureTable<'a> {
    doc: &'a Document,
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
                let mut transform_metadata = raw.metadata(self.doc)?;
                // The extension selects the effective UV set. Keep the
                // original core set as metadata for fallback consumers.
                if let Some(override_uv) = raw.tex_coord {
                    if let Some(core_uv) = info.tex_coord {
                        details.insert("texCoord".into(), MetadataValue::Uint(core_uv.into()));
                    }
                    transform_metadata
                        .insert("texCoord".into(), MetadataValue::Uint(override_uv.into()));
                    binding.uv_set = override_uv;
                }
                keep_metadata(&mut details, name, transform_metadata);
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
        DiffuseTransmission => ("diffuseTransmissionTexture", Some(Swizzle::ALPHA)),
        DiffuseTransmissionColor => ("diffuseTransmissionColorTexture", None),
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
