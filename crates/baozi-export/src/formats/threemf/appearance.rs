use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    hash::Hash,
    io::Write,
};

use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, ColorChannel, ColorInterpretation, ImageData, ImageId,
    Material, MaterialId, MipmapFilter, Primitive, Sampler, SamplerId, Scene, ShadingModel,
    TexcoordChannel, TexcoordValues, TexelFilter, TextureAddressMode, TextureBinding,
    TextureBlendOp, TextureChannelSwizzle, TextureId, TextureRole, TextureTransform, Vec2,
};

use crate::{ExportContext, ExportError, util::infer_image_extension};

use super::{MAX_COUNT, ResourceIds, Xml, xml::checked_attribute};

const BASE_GROUP: u32 = 1;
const COLOR_GROUP: u32 = 2;

#[derive(Clone, Copy)]
pub(super) struct Property {
    pub(super) group: u32,
    pub(super) indices: [u32; 3],
}

pub(super) enum Style<'a> {
    Plain,
    Base(Property),
    Colors(&'a ColorChannel),
    Texture(usize, &'a TexcoordChannel, TextureTransform),
}

#[derive(Default)]
pub(super) struct FaceLosses {
    color_precision: bool,
    color_alpha: bool,
    uv_precision: bool,
}

impl FaceLosses {
    pub(super) fn report(
        &self,
        label: &str,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        for (lost, code, reason) in [
            (
                self.color_alpha,
                "3mf.color_alpha",
                "3MF single-layer corner colors are opaque",
            ),
            (
                self.color_precision,
                "3mf.color_precision",
                "3MF corner colors were quantized to 8-bit sRGB",
            ),
            (
                self.uv_precision,
                "3mf.uv_precision",
                "3MF bottom-left V coordinates lost precision in f32",
            ),
        ] {
            if lost {
                ctx.warn_loss(code, format!("{label}: {reason}"))?;
            }
        }
        Ok(())
    }
}

struct Base<'a> {
    name: &'a str,
    rgba: [u8; 4],
}

struct TextureDef {
    image: usize,
    id: u32,
    group: u32,
    sampler: SamplerDef,
    uv: Table<[u32; 2]>,
}

struct SamplerDef {
    u: &'static str,
    v: &'static str,
    filter: &'static str,
}

pub(super) struct PackedImage<'a> {
    pub(super) target: String,
    pub(super) bytes: &'a [u8],
    mime: &'static str,
}

struct Table<K> {
    index: HashMap<K, u32>,
    values: Vec<K>,
}

impl<K: Copy + Eq + Hash> Table<K> {
    fn new() -> Self {
        Self {
            index: HashMap::new(),
            values: Vec::new(),
        }
    }

    fn get_or_insert(&mut self, key: K) -> Result<u32, ExportError> {
        Ok(match self.index.entry(key) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let index = table_index(self.values.len())?;
                self.values.push(key);
                *entry.insert(index)
            }
        })
    }
}

pub(super) struct Appearance<'a> {
    scene: &'a Scene,
    bases: Vec<Base<'a>>,
    base_indices: HashMap<MaterialId, u32>,
    colors: Table<[u8; 3]>,
    textures: Vec<TextureDef>,
    texture_indices: HashMap<TextureId, Option<usize>>,
    images: Vec<PackedImage<'a>>,
    image_indices: HashMap<ImageId, usize>,
    used_materials: HashSet<MaterialId>,
    used_samplers: HashSet<SamplerId>,
}

impl<'a> Appearance<'a> {
    pub(super) fn new(scene: &'a Scene) -> Self {
        Self {
            scene,
            bases: Vec::new(),
            base_indices: HashMap::new(),
            colors: Table::new(),
            textures: Vec::new(),
            texture_indices: HashMap::new(),
            images: Vec::new(),
            image_indices: HashMap::new(),
            used_materials: HashSet::new(),
            used_samplers: HashSet::new(),
        }
    }

    pub(super) fn plan_style(
        &mut self,
        primitive: &'a Primitive,
        label: &str,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Style<'a>, ExportError> {
        let color = match primitive.primary_color() {
            Some(color) if color.color_space == ColorInterpretation::Data => {
                ctx.warn_loss(
                    "3mf.color_semantics",
                    format!("{label}: 3MF cannot store non-color values in a color group"),
                )?;
                None
            }
            color => color,
        };
        if primitive.colors.len() > 1 || color.is_some_and(|channel| channel.name.is_some()) {
            ctx.warn_loss(
                "3mf.color_channels",
                format!("{label}: 3MF has one unnamed color channel"),
            )?;
        }
        let mut base = None;
        if let Some(id) = primitive.material {
            let material = &self.scene[id];
            if self.used_materials.insert(id) {
                check_material(material, id, ctx)?;
            }
            let factor = display_color(material);
            if let Some(binding) = material.binding(TextureRole::BaseColor)
                && let Some((texture, channel)) =
                    self.plan_texture_binding(primitive, binding, label, ids, ctx)?
            {
                if color.is_some() || factor != [1.0; 4] {
                    ctx.warn_loss("3mf.property_layers", format!("{label}: 3MF keeps the texture and omits the color factor or corner-color layer"))?;
                }
                if material.name.is_some() {
                    ctx.warn_loss(
                        "3mf.material_name",
                        format!("{label}: a 3MF texture group cannot carry a material name"),
                    )?;
                }
                if material.alpha_mode != AlphaMode::Opaque {
                    ctx.warn_loss(
                        "3mf.alpha_mode",
                        format!("{label}: single-layer 3MF textures are opaque"),
                    )?;
                }
                return Ok(Style::Texture(texture, channel, binding.transform));
            }
            base = Some((id, factor));
        }
        if !primitive.texcoords.is_empty() {
            ctx.warn_loss(
                "3mf.uv_channels",
                format!("{label}: 3MF only stores UVs attached to a supported texture"),
            )?;
        }
        Ok(match (color, base) {
            (Some(channel), base) => {
                if base.is_some() {
                    ctx.warn_loss(
                        "3mf.property_layers",
                        format!(
                            "{label}: 3MF keeps corner colors and omits the base material layer"
                        ),
                    )?;
                }
                Style::Colors(channel)
            }
            (None, Some((id, factor))) => Style::Base(self.base(id, factor, ctx)?),
            (None, None) => Style::Plain,
        })
    }

    fn base(
        &mut self,
        id: MaterialId,
        mut color: [f32; 4],
        ctx: &mut ExportContext<'_>,
    ) -> Result<Property, ExportError> {
        let index = match self.base_indices.entry(id) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let material = &self.scene[id];
                match material.alpha_mode {
                    AlphaMode::Opaque if color[3] == 1.0 => (),
                    AlphaMode::Blend(BlendMode::Alpha) if color[3] < 1.0 => (),
                    _ => {
                        ctx.warn_loss("3mf.alpha_mode", format!("material {id}: 3MF only has opaque or straight-alpha base display colors"))?;
                        color[3] = 1.0;
                    }
                }
                let name = checked_attribute(
                    material.name.as_deref(),
                    ctx,
                    "3mf.material_name",
                    format_args!("material {id} name"),
                )?
                .unwrap_or_default();
                let ([r, g, b], rgb_loss) = rgb(
                    [color[0], color[1], color[2]],
                    ColorInterpretation::LinearColor,
                );
                let alpha = quantize(color[3]);
                if rgb_loss || f32::from(alpha) / 255.0 != color[3] {
                    ctx.warn_loss(
                        "3mf.color_precision",
                        format!(
                            "material {id}: 3MF display color was quantized to 8-bit sRGB and alpha"
                        ),
                    )?;
                }
                let index = table_index(self.bases.len())?;
                self.bases.push(Base {
                    name,
                    rgba: [r, g, b, alpha],
                });
                *entry.insert(index)
            }
        };
        Ok(Property {
            group: BASE_GROUP,
            indices: [index; 3],
        })
    }

    fn plan_texture_binding(
        &mut self,
        primitive: &'a Primitive,
        binding: &TextureBinding,
        label: &str,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<(usize, &'a TexcoordChannel)>, ExportError> {
        let Some(channel) = primitive.texcoord(binding.uv_set) else {
            ctx.warn_loss(
                "3mf.uv_channels",
                format!("{label}: the base-color texture has no matching UV channel"),
            )?;
            return Ok(None);
        };
        if primitive.texcoords.len() > 1
            || channel.name.is_some()
            || !matches!(channel.values, TexcoordValues::Vec2(_))
        {
            ctx.warn_loss(
                "3mf.uv_channels",
                format!("{label}: 3MF stores only the bound channel as unnamed two-component UVs"),
            )?;
        }
        if self.scene.space.uv_origin.is_none() {
            ctx.warn_loss(
                "3mf.unknown_uv_origin",
                "assumed bottom-left origin for 3MF texture coordinates",
            )?;
        }
        if binding.transform != TextureTransform::IDENTITY {
            ctx.warn_loss(
                "3mf.texture_transform",
                format!("{label}: 3MF baked the texture transform into its UVs"),
            )?;
        }
        if binding.color_interpretation != ColorInterpretation::SrgbColor
            || !matches!(
                binding.swizzle,
                TextureChannelSwizzle::RGB | TextureChannelSwizzle::RGBA
            )
            || binding.strength != 1.0
            || !matches!(
                binding.blend_op,
                TextureBlendOp::Replace | TextureBlendOp::Multiply
            )
        {
            ctx.warn_loss(
                "3mf.texture_binding",
                format!("{label}: 3MF samples one unmodified sRGB texture"),
            )?;
        }
        Ok(self
            .texture(binding.texture, ids, ctx)?
            .map(|texture| (texture, channel)))
    }

    fn texture(
        &mut self,
        id: TextureId,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<usize>, ExportError> {
        if let Some(&index) = self.texture_indices.get(&id) {
            return Ok(index);
        }
        let texture = &self.scene[id];
        let image = self.image(texture.image, ctx)?;
        let Some(image) = image else {
            self.texture_indices.insert(id, None);
            return Ok(None);
        };
        if texture.name.is_some() {
            ctx.warn_loss(
                "3mf.texture_name",
                format!("texture {id}: 3MF has no separate texture name"),
            )?;
        }
        if !texture.metadata.is_empty() {
            ctx.warn_loss(
                "3mf.metadata",
                format!("texture {id}: 3MF omits texture metadata"),
            )?;
        }
        let sampler = if let Some(sampler) = texture.sampler {
            self.used_samplers.insert(sampler);
            sampler_def(&self.scene[sampler], id, ctx)?
        } else {
            SamplerDef {
                u: "wrap",
                v: "wrap",
                filter: "auto",
            }
        };
        let index = self.textures.len();
        self.textures.push(TextureDef {
            image,
            id: ids.take()?,
            group: ids.take()?,
            sampler,
            uv: Table::new(),
        });
        self.texture_indices.insert(id, Some(index));
        Ok(Some(index))
    }

    fn image(
        &mut self,
        id: ImageId,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<usize>, ExportError> {
        if let Some(&index) = self.image_indices.get(&id) {
            return Ok(Some(index));
        }
        let image = &self.scene[id];
        let format = match (&image.data, infer_image_extension(image)) {
            (ImageData::Encoded { bytes, uri, .. }, Some("png"))
                if bytes.starts_with(b"\x89PNG\r\n\x1a\n") =>
            {
                Some((bytes.as_ref(), uri, "png", "image/png"))
            }
            (ImageData::Encoded { bytes, uri, .. }, Some("jpg"))
                if bytes.starts_with(b"\xff\xd8") =>
            {
                Some((bytes.as_ref(), uri, "jpg", "image/jpeg"))
            }
            _ => None,
        };
        let Some((bytes, uri, extension, mime)) = format else {
            ctx.warn_loss(
                "3mf.image",
                format!(
                    "image {id}: 3MF requires attached PNG or JPEG bytes matching the image format"
                ),
            )?;
            return Ok(None);
        };
        if image
            .name
            .as_deref()
            .is_some_and(|name| uri.as_deref().and_then(|uri| uri.strip_prefix('/')) != Some(name))
        {
            ctx.warn_loss(
                "3mf.image_name",
                format!(
                    "image {id}: 3MF cannot carry an image name independently of its package path"
                ),
            )?;
        }
        if !image.metadata.is_empty() {
            ctx.warn_loss(
                "3mf.metadata",
                format!("image {id}: 3MF omits image metadata"),
            )?;
        }
        let index = self.images.len();
        self.images.push(PackedImage {
            target: format!("/3D/Textures/texture-{}.{}", index + 1, extension),
            bytes,
            mime,
        });
        self.image_indices.insert(id, index);
        Ok(Some(index))
    }

    pub(super) fn face_properties(
        &mut self,
        style: &Style<'_>,
        face: usize,
        (corners, vertices): ([usize; 3], [usize; 3]),
        flip_v: bool,
        losses: &mut FaceLosses,
    ) -> Result<Option<Property>, ExportError> {
        let (group, indices) = match *style {
            Style::Plain => return Ok(None),
            Style::Base(property) => return Ok(Some(property)),
            Style::Colors(channel) => {
                let domain = domain_indices(channel.domain, face, corners, vertices);
                let mut indices = [0; 3];
                for (index, source) in indices.iter_mut().zip(domain) {
                    let [r, g, b, alpha] = channel.values[source];
                    let (color, precision) = rgb([r, g, b], channel.color_space);
                    losses.color_precision |= precision;
                    losses.color_alpha |= alpha != 1.0;
                    *index = self.colors.get_or_insert(color)?;
                }
                (COLOR_GROUP, indices)
            }
            Style::Texture(texture, channel, transform) => {
                let texture = &mut self.textures[texture];
                let domain = domain_indices(channel.domain, face, corners, vertices);
                let mut indices = [0; 3];
                for (index, source) in indices.iter_mut().zip(domain) {
                    let [mut u, mut v] = match &channel.values {
                        TexcoordValues::Vec2(values) => values[source],
                        TexcoordValues::Vec3(values) => [values[source][0], values[source][1]],
                        _ => return Err(ExportError::invalid_data("unrecognized UV layout")),
                    };
                    if transform != TextureTransform::IDENTITY {
                        [u, v] = transform.apply(Vec2::new(u, v)).to_array();
                    }
                    if flip_v {
                        let flipped = 1.0 - v;
                        losses.uv_precision |=
                            1.0 - flipped != v || f64::from(flipped) != 1.0 - f64::from(v);
                        v = flipped;
                    }
                    if !u.is_finite() || !v.is_finite() {
                        return Err(ExportError::invalid_data(
                            "transformed 3MF UV coordinate overflows",
                        ));
                    }
                    *index = texture.uv.get_or_insert([u.to_bits(), v.to_bits()])?;
                }
                (texture.group, indices)
            }
        };
        Ok(Some(Property { group, indices }))
    }

    pub(super) fn finish(&self, ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
        for (represented, defined, resource) in [
            (
                self.used_materials.len(),
                self.scene.materials.len(),
                "materials",
            ),
            (
                self.texture_indices.len(),
                self.scene.textures.len(),
                "textures",
            ),
            (self.image_indices.len(), self.scene.images.len(), "images"),
            (
                self.used_samplers.len(),
                self.scene.samplers.len(),
                "samplers",
            ),
        ] {
            if represented < defined {
                ctx.warn_loss(
                    "3mf.unused_resources",
                    format!("3MF omitted unreferenced or unsupported {resource}"),
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn uses_extension(&self) -> bool {
        !self.colors.values.is_empty() || !self.textures.is_empty()
    }

    pub(super) fn images(&self) -> &[PackedImage<'a>] {
        &self.images
    }

    pub(super) fn write<W: Write>(
        &self,
        xml: &mut Xml<W>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        if !self.bases.is_empty() {
            xml.start("basematerials", &[("id", &BASE_GROUP.to_string())])?;
            for base in &self.bases {
                ctx.check_cancelled()?;
                let [r, g, b, a] = base.rgba;
                xml.empty(
                    "base",
                    &[
                        ("name", base.name),
                        ("displaycolor", &format!("#{r:02X}{g:02X}{b:02X}{a:02X}")),
                    ],
                )?;
            }
            xml.end("basematerials")?;
        }
        if !self.colors.values.is_empty() {
            xml.start("m:colorgroup", &[("id", &COLOR_GROUP.to_string())])?;
            for (index, &[r, g, b]) in self.colors.values.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    ctx.check_cancelled()?;
                }
                xml.empty("m:color", &[("color", &format!("#{r:02X}{g:02X}{b:02X}"))])?;
            }
            xml.end("m:colorgroup")?;
        }
        for texture in &self.textures {
            ctx.check_cancelled()?;
            let image = &self.images[texture.image];
            let id = texture.id.to_string();
            xml.empty(
                "m:texture2d",
                &[
                    ("id", &id),
                    ("path", &image.target),
                    ("contenttype", image.mime),
                    ("tilestyleu", texture.sampler.u),
                    ("tilestylev", texture.sampler.v),
                    ("filter", texture.sampler.filter),
                ],
            )?;
            xml.start(
                "m:texture2dgroup",
                &[("id", &texture.group.to_string()), ("texid", &id)],
            )?;
            for (index, &[u, v]) in texture.uv.values.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    ctx.check_cancelled()?;
                }
                let [u, v] = [u, v].map(|bits| f32::from_bits(bits).to_string());
                xml.empty("m:tex2coord", &[("u", &u), ("v", &v)])?;
            }
            xml.end("m:texture2dgroup")?;
        }
        Ok(())
    }
}

fn check_material(
    material: &Material,
    id: MaterialId,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if material.shading_model != ShadingModel::PbrMetallicRoughness
        || material
            .pbr_metallic_roughness
            .is_some_and(|pbr| pbr.metallic != 0.0 || pbr.roughness != 1.0)
        || material.pbr_specular_glossiness.is_some()
        || material.legacy.is_some()
        || material.emissive != [0.0; 3]
        || material.emissive_strength != 1.0
        || material.ior.is_some()
        || material.specular.is_some()
        || material.clearcoat.is_some()
        || material.transmission.is_some()
        || material.volume.is_some()
        || material.sheen.is_some()
        || material.anisotropy.is_some()
        || material.iridescence.is_some()
        || material.toon.is_some()
    {
        ctx.warn_loss(
            "3mf.material_lobes",
            format!("material {id}: 3MF keeps only the base display color and texture"),
        )?;
    }
    if material.double_sided {
        ctx.warn_loss(
            "3mf.double_sided",
            format!("material {id}: 3MF cannot declare double-sided shading"),
        )?;
    }
    if material.bindings.len() > usize::from(material.binding(TextureRole::BaseColor).is_some()) {
        ctx.warn_loss(
            "3mf.texture_binding",
            format!("material {id}: 3MF omits extra texture layers and non-base-color bindings"),
        )?;
    }
    if !material.metadata.is_empty() {
        ctx.warn_loss(
            "3mf.metadata",
            format!("material {id}: 3MF omits material metadata"),
        )?;
    }
    Ok(())
}

fn display_color(material: &Material) -> [f32; 4] {
    let base = material
        .pbr_metallic_roughness
        .map_or([1.0; 4], |pbr| pbr.base_color);
    match material.shading_model {
        ShadingModel::PbrSpecularGlossiness => material
            .pbr_specular_glossiness
            .map_or(base, |pbr| pbr.diffuse),
        ShadingModel::LegacyPhong => material.legacy.map_or(base, |legacy| {
            let [r, g, b] = legacy.diffuse;
            [r, g, b, legacy.opacity]
        }),
        _ => base,
    }
}

fn sampler_def(
    sampler: &Sampler,
    id: TextureId,
    ctx: &mut ExportContext<'_>,
) -> Result<SamplerDef, ExportError> {
    fn tiling(mode: TextureAddressMode) -> Option<&'static str> {
        match mode {
            TextureAddressMode::Repeat => Some("wrap"),
            TextureAddressMode::MirroredRepeat => Some("mirror"),
            TextureAddressMode::ClampToEdge => Some("clamp"),
            _ => None,
        }
    }
    let u = tiling(sampler.address_u);
    let v = tiling(sampler.address_v);
    let filter = match (sampler.minification, sampler.magnification, sampler.mipmap) {
        (TexelFilter::Nearest, TexelFilter::Nearest, MipmapFilter::None) => Some("nearest"),
        (TexelFilter::Linear, TexelFilter::Linear, MipmapFilter::None) => Some("linear"),
        (TexelFilter::Linear, TexelFilter::Linear, MipmapFilter::Linear) => Some("auto"),
        _ => None,
    };
    if u.is_none()
        || v.is_none()
        || filter.is_none()
        || sampler.address_w != TextureAddressMode::Repeat
    {
        ctx.warn_loss(
            "3mf.sampler",
            format!("texture {id}: 3MF cannot preserve the authored filter or addressing modes"),
        )?;
    }
    if sampler.name.is_some() || !sampler.metadata.is_empty() {
        ctx.warn_loss(
            "3mf.sampler_metadata",
            format!("texture {id}: 3MF omits the sampler name and metadata"),
        )?;
    }
    Ok(SamplerDef {
        u: u.unwrap_or("clamp"),
        v: v.unwrap_or("clamp"),
        filter: filter.unwrap_or("auto"),
    })
}

fn domain_indices(
    domain: AttributeDomain,
    face: usize,
    corners: [usize; 3],
    vertices: [usize; 3],
) -> [usize; 3] {
    match domain {
        AttributeDomain::Vertex => vertices,
        AttributeDomain::Corner => corners,
        AttributeDomain::Face => [face; 3],
        _ => unreachable!("validated attribute domain"),
    }
}

fn table_index(len: usize) -> Result<u32, ExportError> {
    if len >= MAX_COUNT {
        return Err(ExportError::invalid_data(
            "3MF property index limit exceeded",
        ));
    }
    Ok(len as u32)
}

fn quantize(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rgb(values: [f32; 3], space: ColorInterpretation) -> ([u8; 3], bool) {
    let mut rounded = false;
    let encoded = values.map(|value| {
        let linear = space == ColorInterpretation::LinearColor;
        let srgb = if linear {
            ColorInterpretation::linear_to_srgb_channel(value)
        } else {
            value
        };
        let byte = quantize(srgb);
        let decoded = f32::from(byte) / 255.0;
        if linear {
            // The importer applies the transfer in f32. Accept that lattice and the core one.
            let imported = if decoded <= 0.04045 {
                decoded / 12.92
            } else {
                ((decoded + 0.055) / 1.055).powf(2.4)
            };
            rounded |=
                value != imported && value != ColorInterpretation::srgb_to_linear_channel(decoded);
        } else {
            rounded |= value != decoded;
        }
        byte
    });
    (encoded, rounded)
}
