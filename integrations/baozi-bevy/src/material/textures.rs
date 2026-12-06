use std::collections::HashMap;

use baozi::{
    CancellationToken, ImportLimits, Scene, SharedBytes,
    image_codec::{
        DecodeImagesToRaw, DecodeLimits, ImageContainerFormat, decode_image_rgba8,
        inspect_image_data,
    },
    postprocess::{PassContext, PostProcessError, PostProcessPass},
    scene::{
        ColorInterpretation, Image as BaoziImage, ImageData, ImageId, Material, MipmapFilter,
        PixelFormat, Sampler, SamplerId, TexelFilter, TextureAddressMode, TextureBinding,
        TextureBlendOp, TextureChannel, TextureChannelSwizzle, TextureTransform,
    },
};
use bevy::{
    asset::{LoadContext, RenderAssetUsages},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    math::{Affine2, Mat2},
    mesh::UvChannel,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use crate::{BaoziLoadError, report::ProjectionDiagnostics};

use super::warn_binding;

pub(crate) struct DecodeImages {
    decoder: DecodeImagesToRaw,
    max_output_bytes: u64,
}

impl DecodeImages {
    pub(crate) fn new(limits: ImportLimits) -> Self {
        const DEFAULT_DECODED_IMAGE_BYTES: u64 = 512 * 1024 * 1024;
        let max_output_bytes = limits.max_image_bytes.min(DEFAULT_DECODED_IMAGE_BYTES);
        Self {
            decoder: DecodeImagesToRaw::new()
                .with_limits(DecodeLimits::from_import_limits(limits))
                .with_max_output_bytes(max_output_bytes as usize),
            max_output_bytes,
        }
    }
}

impl PostProcessPass for DecodeImages {
    fn name(&self) -> &'static str {
        self.decoder.name()
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let mut remaining = self.max_output_bytes;
        // Reserve the aggregate output from headers before the codec can enter either decode path.
        for (index, image) in scene.images.iter().enumerate() {
            context.check_cancelled()?;
            if !matches!(image.data, ImageData::Encoded { .. }) {
                continue;
            }
            let metadata = inspect_image_data(&image.data);
            if matches!(
                metadata.format,
                ImageContainerFormat::Ktx2 | ImageContainerFormat::Unknown
            ) {
                return Err(PostProcessError::invalid(
                    "unsupported encoded image format",
                ));
            }
            let over_budget = || {
                PostProcessError::invalid(format!(
                    "decoded image {index} exceeds the remaining output budget of {remaining} bytes"
                ))
            };
            let bytes = match metadata.decoded_rgba_bytes_estimate {
                Some(bytes) => bytes,
                None if metadata.width.is_some() => return Err(over_budget()),
                None => {
                    return Err(PostProcessError::invalid(format!(
                        "could not read dimensions from {} image {index}",
                        metadata.format.as_str()
                    )));
                }
            };
            remaining = remaining.checked_sub(bytes).ok_or_else(over_budget)?;
        }
        self.decoder.run(scene, context)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Slot {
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
pub(super) struct TextureInput<'a> {
    pub(super) binding: &'a TextureBinding,
    image_id: ImageId,
    sampler: Option<&'a Sampler>,
    sampler_id: Option<SamplerId>,
    extent: Extent3d,
    pub(super) transform: Affine2,
}

impl TextureInput<'_> {
    pub(super) fn can_pack_with(self, other: Self) -> bool {
        self.extent == other.extent
            && self.binding.uv_set == other.binding.uv_set
            && self.transform == other.transform
            && sampler(self.sampler) == sampler(other.sampler)
    }

    pub(super) fn channel(self) -> UvChannel {
        if self.binding.uv_set == 0 {
            UvChannel::Uv0
        } else {
            UvChannel::Uv1
        }
    }
}

pub(super) struct ImagePlan<'a> {
    source: &'a Scene,
    cache: HashMap<ImageKey, Handle<Image>>,
    pub(super) uploads: Vec<ImageUpload>,
    bytes: u64,
    limit: u64,
}

impl<'a> ImagePlan<'a> {
    pub(super) fn new(source: &'a Scene, limit: u64) -> Self {
        Self {
            source,
            cache: HashMap::new(),
            uploads: Vec::new(),
            bytes: 0,
            limit,
        }
    }

    pub(super) fn resolve(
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

    pub(super) fn get(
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

    pub(super) fn pack(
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

pub(super) struct ImageUpload {
    key: ImageKey,
    extent: Extent3d,
    size: usize,
}

impl ImageUpload {
    fn pixels(
        &self,
        images: &[BaoziImage],
        limits: DecodeLimits,
    ) -> Result<Vec<u8>, BaoziLoadError> {
        let decode = |image: ImageId| rgba8(&images[image.index()], limits);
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

fn rgba8(image: &BaoziImage, limits: DecodeLimits) -> Result<SharedBytes, BaoziLoadError> {
    if let ImageData::Pixels {
        format: PixelFormat::Rgba8,
        bytes,
        ..
    } = &image.data
    {
        return Ok(bytes.clone());
    }
    decode_image_rgba8(image, limits, &CancellationToken::new())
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

pub(super) fn finish_images(
    uploads: &[ImageUpload],
    images: Vec<BaoziImage>,
    samplers: &[Sampler],
    limits: DecodeLimits,
    context: &mut LoadContext<'_>,
) -> Result<(), BaoziLoadError> {
    // Keep the final distinct direct upload pending until every other upload has read the pixels.
    let mut last_direct = None;
    for (index, upload) in uploads.iter().enumerate() {
        if let ImageSource::Direct(image) = upload.key.source {
            last_direct.get_or_insert_with(|| vec![None; images.len()])[image.index()] =
                Some(index);
        }
    }
    for (index, upload) in uploads.iter().enumerate() {
        if let ImageSource::Direct(image) = upload.key.source
            && last_direct.as_ref().and_then(|last| last[image.index()]) == Some(index)
        {
            continue;
        }
        upload.write(index, upload.pixels(&images, limits)?, samplers, context);
    }
    for (image, index) in images.into_iter().zip(last_direct.into_iter().flatten()) {
        let Some(index) = index else { continue };
        let bytes = match image.data {
            ImageData::Pixels {
                format: PixelFormat::Rgba8,
                bytes,
                ..
            } => bytes,
            _ => rgba8(&image, limits)?,
        };
        uploads[index].write(index, bytes.into_vec(), samplers, context);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use baozi::{
        AssetPath,
        scene::{Texture, TextureId, TextureRole},
    };

    use super::*;
    use crate::material::emission;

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
                rgba8(
                    &scene.images[input.image_id.index()],
                    DecodeLimits::default()
                )
                .unwrap()
                .as_ref(),
                [64, 128, 192, 255]
            );
        }
    }
}
