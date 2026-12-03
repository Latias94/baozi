use std::collections::HashMap;

use baozi::{
    CancellationToken, ImportLimits, Scene, SharedBytes,
    image_codec::{DecodeLimits, decode_image_rgba8},
    scene::{
        AlphaMode as BaoziAlphaMode, BlendMode, ColorInterpretation, Image as BaoziImage,
        ImageData, ImageId, Material, MaterialId, MipmapFilter, PixelFormat, Sampler, SamplerId,
        ShadingModel, TexelFilter, TextureAddressMode, TextureBinding, TextureBlendOp,
        TextureChannel, TextureChannelSwizzle, TextureRole, TextureTransform,
    },
};
use bevy::{
    asset::{LoadContext, RenderAssetUsages},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    math::{Affine2, Mat2},
    mesh::UvChannel,
    prelude::*,
    render::render_resource::{Extent3d, Face, TextureDimension, TextureFormat},
};

use crate::{BaoziLoadError, labeled, report::ProjectionDiagnostics};

pub(crate) struct MaterialAssets {
    authored: Vec<Handle<StandardMaterial>>,
    fallback: Handle<StandardMaterial>,
    uploads: Vec<ImageUpload>,
}

impl MaterialAssets {
    pub(crate) fn get(&self, id: Option<MaterialId>) -> &Handle<StandardMaterial> {
        id.map_or(&self.fallback, |id| &self.authored[id.index()])
    }

    pub(crate) fn finish_images(
        self,
        images: Vec<BaoziImage>,
        samplers: &[Sampler],
        context: &mut LoadContext<'_>,
    ) -> Result<(), BaoziLoadError> {
        // Keep the final distinct direct upload pending until every other upload has read the pixels.
        let mut last_direct = None;
        for (index, upload) in self.uploads.iter().enumerate() {
            if let ImageSource::Direct(image) = upload.key.source {
                last_direct.get_or_insert_with(|| vec![None; images.len()])[image.index()] =
                    Some(index);
            }
        }
        for (index, upload) in self.uploads.iter().enumerate() {
            if let ImageSource::Direct(image) = upload.key.source
                && last_direct.as_ref().and_then(|last| last[image.index()]) == Some(index)
            {
                continue;
            }
            upload.write(index, upload.pixels(&images)?, samplers, context);
        }
        for (image, index) in images.into_iter().zip(last_direct.into_iter().flatten()) {
            let Some(index) = index else { continue };
            let bytes = match image.data {
                ImageData::Pixels {
                    format: PixelFormat::Rgba8,
                    bytes,
                    ..
                } => bytes,
                _ => rgba8(&image)?,
            };
            self.uploads[index].write(index, bytes.into_vec(), samplers, context);
        }
        Ok(())
    }
}

pub(crate) fn project(
    source: &Scene,
    context: &mut LoadContext<'_>,
    limits: &ImportLimits,
    warnings: &mut ProjectionDiagnostics<'_>,
) -> Result<MaterialAssets, BaoziLoadError> {
    let mut images = ImagePlan::new(source, limits.max_image_bytes);
    let mut authored = Vec::with_capacity(source.materials.len());
    for (index, material) in source.materials.iter().enumerate() {
        let value = material_asset(material, &mut images, context, warnings)?;
        authored.push(labeled(context, format!("Material{index}"), value));
    }
    Ok(MaterialAssets {
        authored,
        fallback: labeled(
            context,
            "MaterialDefault".into(),
            StandardMaterial::default(),
        ),
        uploads: images.uploads,
    })
}

fn material_asset<'a>(
    material: &'a Material,
    images: &mut ImagePlan<'a>,
    context: &mut LoadContext<'_>,
    warnings: &mut ProjectionDiagnostics<'_>,
) -> Result<StandardMaterial, BaoziLoadError> {
    let factors = material.pbr_metallic_roughness.unwrap_or_default();
    let [red, green, blue, alpha] = factors.base_color;
    let mut out = StandardMaterial {
        base_color: Color::linear_rgba(red, green, blue, alpha),
        metallic: factors.metallic,
        perceptual_roughness: factors.roughness,
        alpha_mode: match material.alpha_mode {
            BaoziAlphaMode::Opaque => AlphaMode::Opaque,
            BaoziAlphaMode::Mask { cutoff } => AlphaMode::Mask(cutoff),
            BaoziAlphaMode::Blend(BlendMode::Alpha) => AlphaMode::Blend,
            BaoziAlphaMode::Blend(BlendMode::PremultipliedAlpha) => AlphaMode::Premultiplied,
            BaoziAlphaMode::Blend(BlendMode::Additive) => AlphaMode::Add,
            BaoziAlphaMode::Blend(BlendMode::Multiply) => AlphaMode::Multiply,
            _ => return Err(BaoziLoadError::Projection("unknown alpha mode".into())),
        },
        unlit: material.shading_model == ShadingModel::Unlit,
        double_sided: material.double_sided,
        cull_mode: (!material.double_sided).then_some(Face::Back),
        ..default()
    };
    if let Some(ior) = material.ior {
        let ratio = (f64::from(ior) - 1.0) / (f64::from(ior) + 1.0);
        out.reflectance = (ratio.abs() / 0.4) as f32;
        if ior > 0.0 {
            out.ior = ior;
        }
    }
    let bindings = Bindings::new(material, warnings);
    let mut emissive_gain = 1.0;
    let mut uv_transform = None;
    for (slot, binding) in [
        (Slot::Color, bindings.base_color.or(bindings.diffuse)),
        (Slot::Emissive, bindings.emissive),
        (Slot::MetallicRoughness, bindings.packed),
        (Slot::Normal, bindings.normal),
        (Slot::Occlusion, bindings.occlusion),
    ] {
        if slot == Slot::MetallicRoughness && binding.is_none() {
            let metallic = images.resolve(material, bindings.metallic, uv_transform, warnings)?;
            let mut roughness =
                images.resolve(material, bindings.roughness, uv_transform, warnings)?;
            if let (Some(metallic), Some(other)) = (metallic, roughness)
                && !metallic.can_pack_with(other)
            {
                warn_binding(
                    warnings,
                    material,
                    TextureRole::Roughness,
                    "cannot pack with the metallic texture (UVs, sampler or dimensions differ)",
                );
                roughness = None;
            }
            if let Some(first) = metallic.or(roughness) {
                out.metallic_roughness_texture =
                    Some(images.pack(first, metallic, roughness, context)?);
                out.metallic_roughness_channel = first.channel();
                uv_transform = Some(first.transform);
            }
            continue;
        }
        let Some(input) = images.resolve(material, binding, uv_transform, warnings)? else {
            continue;
        };
        let image = images.get(input, slot, context)?;
        uv_transform = Some(input.transform);
        match slot {
            Slot::Color => {
                out.base_color_texture = Some(image);
                out.base_color_channel = input.channel();
            }
            Slot::Emissive => {
                out.emissive_texture = Some(image);
                out.emissive_channel = input.channel();
                emissive_gain = input.binding.strength;
            }
            Slot::MetallicRoughness => {
                out.metallic_roughness_texture = Some(image);
                out.metallic_roughness_channel = input.channel();
            }
            Slot::Normal => {
                out.normal_map_texture = Some(image);
                out.normal_map_channel = input.channel();
            }
            Slot::Occlusion => {
                out.occlusion_texture = Some(image);
                out.occlusion_channel = input.channel();
            }
        }
    }
    out.emissive = emission(material, emissive_gain)?;
    if let Some(transform) = uv_transform {
        out.uv_transform = transform;
    }
    Ok(out)
}

fn emission(material: &Material, gain: f32) -> Result<LinearRgba, BaoziLoadError> {
    let multiplier = f64::from(material.emissive_strength) * f64::from(gain);
    let channels = material
        .emissive
        .map(|part| (f64::from(part) * multiplier) as f32);
    if !channels.into_iter().all(f32::is_finite) {
        return Err(BaoziLoadError::Projection("emission exceeds f32".into()));
    }
    let [red, green, blue] = channels;
    Ok(LinearRgba::rgb(red, green, blue))
}

#[derive(Default)]
struct Bindings<'a> {
    base_color: Option<&'a TextureBinding>,
    diffuse: Option<&'a TextureBinding>,
    emissive: Option<&'a TextureBinding>,
    packed: Option<&'a TextureBinding>,
    metallic: Option<&'a TextureBinding>,
    roughness: Option<&'a TextureBinding>,
    normal: Option<&'a TextureBinding>,
    occlusion: Option<&'a TextureBinding>,
}

impl<'a> Bindings<'a> {
    fn new(material: &'a Material, warnings: &mut ProjectionDiagnostics<'_>) -> Self {
        let mut slots = Self::default();
        for binding in &material.bindings {
            let slot = match binding.role {
                TextureRole::BaseColor => &mut slots.base_color,
                TextureRole::Diffuse => &mut slots.diffuse,
                TextureRole::Emissive => &mut slots.emissive,
                TextureRole::MetallicRoughness => &mut slots.packed,
                TextureRole::Metallic => &mut slots.metallic,
                TextureRole::Roughness => &mut slots.roughness,
                TextureRole::Normal => &mut slots.normal,
                TextureRole::Occlusion => &mut slots.occlusion,
                _ => {
                    warn_binding(
                        warnings,
                        material,
                        binding.role,
                        "not projected to StandardMaterial",
                    );
                    continue;
                }
            };
            if slot.is_some() {
                warn_binding(
                    warnings,
                    material,
                    binding.role,
                    "only the first layer is considered",
                );
            } else {
                *slot = Some(binding);
            }
        }
        if slots.base_color.is_some() && slots.diffuse.is_some() {
            warn_binding(
                warnings,
                material,
                TextureRole::Diffuse,
                "the base color texture takes precedence",
            );
        }
        if slots.packed.is_some() {
            for binding in [slots.metallic, slots.roughness].into_iter().flatten() {
                warn_binding(
                    warnings,
                    material,
                    binding.role,
                    "the packed metallic-roughness texture takes precedence",
                );
            }
        }
        slots
    }
}

fn warn_binding(
    warnings: &mut ProjectionDiagnostics<'_>,
    material: &Material,
    role: TextureRole,
    reason: &str,
) {
    let message = format_args!(
        "Baozi material {:?}, {role:?} texture: {reason}",
        material.name
    );
    bevy::log::warn!("{message}");
    warnings.warning("bevy-material-texture", message);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
    Color,
    Emissive,
    MetallicRoughness,
    Normal,
    Occlusion,
}

impl Slot {
    fn rewrite(self, binding: &TextureBinding) -> Option<Rewrite> {
        let native = match self {
            Self::Color => TextureChannelSwizzle::RGBA,
            Self::MetallicRoughness => TextureChannelSwizzle::BLUE_GREEN,
            Self::Emissive | Self::Normal => TextureChannelSwizzle::RGB,
            Self::Occlusion => TextureChannelSwizzle::RED,
        };
        let strength = if self == Self::Emissive {
            1.0
        } else {
            binding.strength
        };
        (native != binding.swizzle || strength != 1.0).then_some(Rewrite {
            slot: self,
            swizzle: binding.swizzle,
            strength: strength.to_bits(),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Rewrite {
    slot: Slot,
    swizzle: TextureChannelSwizzle,
    strength: u32,
}

impl Rewrite {
    fn pixel(self, texel: [u8; 4], srgb: bool) -> [u8; 4] {
        let lanes = self.swizzle.as_slice();
        let sample =
            |lane: usize| channel_value(texel, *lanes.get(lane).unwrap_or(&TextureChannel::One));
        let strength = f32::from_bits(self.strength);
        let scale_color = |lane| {
            let value = sample(lane);
            if srgb {
                ColorInterpretation::linear_to_srgb_channel(
                    ColorInterpretation::srgb_to_linear_channel(value) * strength,
                )
            } else {
                value * strength
            }
        };
        let cooked = match self.slot {
            Slot::Color | Slot::Emissive => {
                [scale_color(0), scale_color(1), scale_color(2), sample(3)]
            }
            Slot::MetallicRoughness => [1.0, sample(1) * strength, sample(0) * strength, 1.0],
            Slot::Occlusion => [1.0 + strength * (sample(0) - 1.0), 1.0, 1.0, 1.0],
            Slot::Normal => {
                let x = 2.0 * sample(0) - 1.0;
                let y = 2.0 * sample(1) - 1.0;
                let z = if lanes.len() == 2 {
                    (1.0 - x * x - y * y).max(0.0).sqrt()
                } else {
                    2.0 * sample(2) - 1.0
                };
                let direction = Vec3::new(x * strength, y * strength, z)
                    .try_normalize()
                    .unwrap_or(Vec3::Z);
                let [x, y, z] = (direction * 0.5 + Vec3::splat(0.5)).to_array();
                [x, y, z, 1.0]
            }
        };
        cooked.map(unorm8)
    }
}

fn channel_value(texel: [u8; 4], channel: TextureChannel) -> f32 {
    use TextureChannel::{Alpha, Blue, Green, One, Red, Zero};
    let byte = match channel {
        Red => texel[0],
        Green => texel[1],
        Blue => texel[2],
        Alpha => texel[3],
        Zero => 0,
        One => 255,
    };
    f32::from(byte) / 255.0
}

fn unorm8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ImageKey {
    source: ImageSource,
    sampler: Option<SamplerId>,
    srgb: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ImageSource {
    Direct(ImageId),
    Rewritten(ImageId, Rewrite),
    Packed {
        metallic: Option<ScalarSample>,
        roughness: Option<ScalarSample>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ScalarSample {
    image: ImageId,
    channel: TextureChannel,
    strength: u32,
}

impl ScalarSample {
    fn new(input: TextureInput<'_>) -> Self {
        Self {
            image: input.image_id,
            channel: input.binding.swizzle.as_slice()[0],
            strength: input.binding.strength.to_bits(),
        }
    }

    fn pixel(self, texel: [u8; 4]) -> u8 {
        unorm8(channel_value(texel, self.channel) * f32::from_bits(self.strength))
    }
}

#[derive(Clone, Copy)]
struct TextureInput<'a> {
    binding: &'a TextureBinding,
    image_id: ImageId,
    sampler: Option<&'a Sampler>,
    sampler_id: Option<SamplerId>,
    extent: Extent3d,
    transform: Affine2,
}

impl TextureInput<'_> {
    fn can_pack_with(self, other: Self) -> bool {
        self.extent == other.extent
            && self.binding.uv_set == other.binding.uv_set
            && self.transform == other.transform
            && sampler(self.sampler) == sampler(other.sampler)
    }

    fn channel(self) -> UvChannel {
        if self.binding.uv_set == 0 {
            UvChannel::Uv0
        } else {
            UvChannel::Uv1
        }
    }
}

struct ImagePlan<'a> {
    source: &'a Scene,
    cache: HashMap<ImageKey, Handle<Image>>,
    uploads: Vec<ImageUpload>,
    bytes: u64,
    limit: u64,
}

impl<'a> ImagePlan<'a> {
    fn new(source: &'a Scene, limit: u64) -> Self {
        Self {
            source,
            cache: HashMap::new(),
            uploads: Vec::new(),
            bytes: 0,
            limit,
        }
    }

    fn resolve(
        &self,
        material: &Material,
        binding: Option<&'a TextureBinding>,
        common: Option<Affine2>,
        warnings: &mut ProjectionDiagnostics<'_>,
    ) -> Result<Option<TextureInput<'a>>, BaoziLoadError> {
        let Some(binding) = binding else {
            return Ok(None);
        };
        let mut warn = |reason| warn_binding(warnings, material, binding.role, reason);
        if !matches!(
            binding.blend_op,
            TextureBlendOp::Replace | TextureBlendOp::Multiply
        ) {
            warn("the requested blend operation is unsupported");
            return Ok(None);
        }
        if binding.uv_set > 1 {
            warn("StandardMaterial supports only UV sets 0 and 1");
            return Ok(None);
        }
        let transform = affine(binding.transform);
        if !transform.is_finite() {
            warn("UV transform exceeds f32");
            return Ok(None);
        }
        if common.is_some_and(|active| active != transform) {
            warn("StandardMaterial supports only one UV transform for all textures");
            return Ok(None);
        }
        let Some(resolved) = self.source.resolve_texture_binding(binding) else {
            return Err(BaoziLoadError::Projection("invalid texture binding".into()));
        };
        let ImageData::Pixels { width, height, .. } = &resolved.image.data else {
            warn("no decoded pixel data is available");
            return Ok(None);
        };
        Ok(Some(TextureInput {
            binding,
            image_id: resolved.texture.image,
            sampler: resolved.sampler,
            sampler_id: resolved.texture.sampler,
            extent: Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            },
            transform,
        }))
    }

    fn get(
        &mut self,
        input: TextureInput<'a>,
        slot: Slot,
        context: &mut LoadContext<'_>,
    ) -> Result<Handle<Image>, BaoziLoadError> {
        let source = match slot.rewrite(input.binding) {
            Some(rewrite) => ImageSource::Rewritten(input.image_id, rewrite),
            None => ImageSource::Direct(input.image_id),
        };
        let key = ImageKey {
            source,
            sampler: input.sampler_id,
            srgb: input.binding.color_interpretation == ColorInterpretation::SrgbColor,
        };
        self.request(key, input.extent, context)
    }

    fn pack(
        &mut self,
        first: TextureInput<'a>,
        metallic: Option<TextureInput<'a>>,
        roughness: Option<TextureInput<'a>>,
        context: &mut LoadContext<'_>,
    ) -> Result<Handle<Image>, BaoziLoadError> {
        let key = ImageKey {
            source: ImageSource::Packed {
                metallic: metallic.map(ScalarSample::new),
                roughness: roughness.map(ScalarSample::new),
            },
            sampler: first.sampler_id,
            srgb: false,
        };
        self.request(key, first.extent, context)
    }

    fn request(
        &mut self,
        key: ImageKey,
        extent: Extent3d,
        context: &mut LoadContext<'_>,
    ) -> Result<Handle<Image>, BaoziLoadError> {
        if let Some(handle) = self.cache.get(&key) {
            return Ok(handle.clone());
        }
        let size = (u64::from(extent.width) * u64::from(extent.height)).saturating_mul(4);
        self.bytes = self.bytes.saturating_add(size);
        ImportLimits::check_bytes("Bevy material texture bytes", self.bytes, self.limit)?;
        let size = usize::try_from(size).map_err(|_| {
            BaoziLoadError::Projection("material texture size exceeds usize".into())
        })?;
        let handle = context.get_label_handle(texture_label(self.uploads.len()));
        self.uploads.push(ImageUpload { key, extent, size });
        self.cache.insert(key, handle.clone());
        Ok(handle)
    }
}

struct ImageUpload {
    key: ImageKey,
    extent: Extent3d,
    size: usize,
}

impl ImageUpload {
    fn pixels(&self, images: &[BaoziImage]) -> Result<Vec<u8>, BaoziLoadError> {
        let decode = |image: ImageId| rgba8(&images[image.index()]);
        match self.key.source {
            ImageSource::Direct(image) => Ok(decode(image)?.into_vec()),
            ImageSource::Rewritten(image, rewrite) => Ok(decode(image)?
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&pixel| rewrite.pixel(pixel, self.key.srgb))
                .collect()),
            ImageSource::Packed {
                metallic,
                roughness,
            } => {
                let map = |sample: Option<ScalarSample>| -> Result<_, BaoziLoadError> {
                    sample
                        .map(|sample| Ok((sample, decode(sample.image)?)))
                        .transpose()
                };
                let metallic = map(metallic)?;
                let roughness = map(roughness)?;
                let sample = |input: &Option<(ScalarSample, SharedBytes)>, index| {
                    input.as_ref().map_or(255, |(map, pixels)| {
                        map.pixel(pixels.as_chunks::<4>().0[index])
                    })
                };
                Ok((0..self.size / 4)
                    .flat_map(|index| {
                        [
                            255,
                            sample(&roughness, index),
                            sample(&metallic, index),
                            255,
                        ]
                    })
                    .collect())
            }
        }
    }

    fn write(
        &self,
        index: usize,
        data: Vec<u8>,
        samplers: &[Sampler],
        context: &mut LoadContext<'_>,
    ) {
        let mut image = Image::new(
            self.extent,
            TextureDimension::D2,
            data,
            if self.key.srgb {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            },
            RenderAssetUsages::default(),
        );
        let sampling = self.key.sampler.map(|id| &samplers[id.index()]);
        image.sampler = ImageSampler::Descriptor(sampler(sampling));
        context.add_labeled_asset(texture_label(index), image);
    }
}

fn texture_label(index: usize) -> String {
    format!("Texture{index}")
}

fn rgba8(image: &BaoziImage) -> Result<SharedBytes, BaoziLoadError> {
    if let ImageData::Pixels {
        format: PixelFormat::Rgba8,
        bytes,
        ..
    } = &image.data
    {
        return Ok(bytes.clone());
    }
    decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new())
        .map(|decoded| decoded.bytes)
        .map_err(|error| {
            BaoziLoadError::Projection(format!("could not expand pixel data: {error}"))
        })
}

fn sampler(sampler: Option<&Sampler>) -> ImageSamplerDescriptor {
    let address = |mode| match mode {
        TextureAddressMode::Repeat => ImageAddressMode::Repeat,
        TextureAddressMode::MirroredRepeat => ImageAddressMode::MirrorRepeat,
        _ => ImageAddressMode::ClampToEdge,
    };
    let filter = |mode| match mode {
        TexelFilter::Nearest => ImageFilterMode::Nearest,
        _ => ImageFilterMode::Linear,
    };
    let default_sampler = Sampler::default();
    let sampler = sampler.unwrap_or(&default_sampler);
    ImageSamplerDescriptor {
        address_mode_u: address(sampler.address_u),
        address_mode_v: address(sampler.address_v),
        address_mode_w: address(sampler.address_w),
        mag_filter: filter(sampler.magnification),
        min_filter: filter(sampler.minification),
        mipmap_filter: match sampler.mipmap {
            MipmapFilter::Linear => ImageFilterMode::Linear,
            _ => ImageFilterMode::Nearest,
        },
        ..default()
    }
}

fn affine(transform: TextureTransform) -> Affine2 {
    let ([[xx, xy], [yx, yy]], [tx, ty]) = transform.to_affine2d();
    Affine2::from_mat2_translation(
        Mat2::from_cols(
            Vec2::new(xx as f32, yx as f32),
            Vec2::new(xy as f32, yy as f32),
        ),
        Vec2::new(tx as f32, ty as f32),
    )
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        sync::{Arc, Mutex},
    };

    use baozi::{
        AssetPath,
        scene::{Texture, TextureId},
    };
    use bevy::log::{Level, tracing, tracing_subscriber};

    use super::*;

    #[test]
    fn emission_keeps_texture_gain_out_of_eight_bit_texels() {
        let mut binding = TextureBinding::new(TextureRole::Emissive, TextureId(0));
        binding.strength = 4.0;
        binding.swizzle = TextureChannelSwizzle::Three([
            TextureChannel::Blue,
            TextureChannel::Red,
            TextureChannel::Green,
        ]);
        let rewrite = Slot::Emissive.rewrite(&binding).unwrap();
        assert_eq!(
            rewrite.pixel([150, 200, 225, 255], true),
            [225, 150, 200, 255]
        );
        let mut material = Material::default();
        material.emissive = [0.75, 0.5, 0.25];
        material.emissive_strength = 2.0;
        assert_eq!(
            emission(&material, binding.strength).unwrap(),
            LinearRgba::rgb(6.0, 4.0, 2.0),
        );
    }

    #[test]
    fn pixel_inputs_expand_and_accept_equivalent_uv_affines() {
        let mut scene = Scene::default();
        let mut material = Material::default();
        for (format, bytes) in [
            (PixelFormat::Rgb8, vec![64, 128, 192]),
            (
                PixelFormat::Rgba16,
                vec![64, 64, 128, 128, 192, 192, 255, 255],
            ),
        ] {
            let index = scene.images.len() as u32;
            scene.images.push(BaoziImage::new(ImageData::Pixels {
                width: 1,
                height: 1,
                format,
                bytes: bytes.into(),
            }));
            scene.textures.push(Texture::new(ImageId(index)));
            let mut binding = TextureBinding::new(TextureRole::BaseColor, TextureId(index));
            binding.transform.scale = baozi::Vec2::new(2.0, 2.0);
            if index != 0 {
                binding.transform.offset = baozi::Vec2::new(0.5, 0.5);
                binding.transform.pivot = baozi::Vec2::new(0.5, 0.5);
            }
            material.bindings.push(binding);
        }
        let images = ImagePlan::new(&scene, 8);
        let mut common = None;
        let mut warnings =
            ProjectionDiagnostics::new(None, AssetPath::new("model.obj").unwrap(), 0);
        for binding in &material.bindings {
            let input = images
                .resolve(&material, Some(binding), common, &mut warnings)
                .unwrap()
                .unwrap();
            common = Some(input.transform);
            assert_eq!(
                rgba8(&scene.images[input.image_id.index()])
                    .unwrap()
                    .as_ref(),
                [64, 128, 192, 255]
            );
        }
    }

    struct LogCapture(Arc<Mutex<Vec<u8>>>);

    impl Write for LogCapture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn selected_diffuse_warns_about_extra_layers_and_unmapped_roles() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let output = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(Level::WARN)
            .without_time()
            .with_ansi(false)
            .with_writer(move || LogCapture(output.clone()))
            .finish();
        let mut material = Material::default();
        for (index, role) in [
            TextureRole::Diffuse,
            TextureRole::Diffuse,
            TextureRole::Opacity,
            TextureRole::Height,
        ]
        .into_iter()
        .enumerate()
        {
            material
                .bindings
                .push(TextureBinding::new(role, TextureId(index as u32)));
        }
        let mut warnings =
            ProjectionDiagnostics::new(None, AssetPath::new("model.obj").unwrap(), 0);
        tracing::subscriber::with_default(subscriber, || {
            let slots = Bindings::new(&material, &mut warnings);
            assert_eq!(slots.diffuse.unwrap().texture, TextureId(0));
        });
        let log = log.lock().unwrap();
        let log = std::str::from_utf8(&log).unwrap();
        assert_eq!(log.matches("Diffuse texture:").count(), 1);
        assert!(log.contains("Opacity texture: not projected"));
        assert!(log.contains("Height texture: not projected"));
    }
}

#[cfg(test)]
#[path = "material/upload_tests.rs"]
mod upload_tests;
