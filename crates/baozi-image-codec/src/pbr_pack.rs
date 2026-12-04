//! Packing of linear PBR texture channels for engine import.

use std::collections::HashMap;

use baozi_core::{
    Image, ImageData, ImageId, Material, Scene, SharedBytes, Texture, TextureBinding,
    TextureBlendOp, TextureChannel, TextureChannelSwizzle as Swizzle, TextureId, TextureRole,
};
use baozi_postprocess::{PassContext, PostProcessError, PostProcessPass};

use crate::{DEFAULT_MAX_OUTPUT_BYTES, DecodeLimits, Rgba, channel_index, png_encode};

const METALLIC_ROUGHNESS: usize = 0;
const METALLIC: usize = 1;
const ROUGHNESS: usize = 2;
const OCCLUSION: usize = 3;

/// Channel arrangement for a packed PBR texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PbrChannelLayout {
    /// glTF, Unreal, Godot, and Bevy ORM with occlusion in red, roughness in green,
    /// and metallic in blue.
    Orm,
    /// Unity Standard and URP with metallic in red, zero in green and blue, and
    /// smoothness (`255 - roughness`) in alpha.
    UnityMetallicSmoothness,
}

impl PbrChannelLayout {
    fn slot(self, role: TextureRole) -> Option<usize> {
        match role {
            TextureRole::MetallicRoughness => Some(METALLIC_ROUGHNESS),
            TextureRole::Metallic => Some(METALLIC),
            TextureRole::Roughness => Some(ROUGHNESS),
            TextureRole::Occlusion if self == Self::Orm => Some(OCCLUSION),
            _ => None,
        }
    }
}

/// Packs material maps into a shared lossless PNG and updates their texture bindings.
///
/// Separate metallic and roughness maps take precedence over the corresponding lanes of a
/// combined map. Sources use nearest-neighbor sampling at the largest width and height.
/// The output texture inherits the sampler from the first available metallic-roughness,
/// metallic, roughness, or occlusion binding, in that order. All edits are committed together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackPbrChannels {
    layout: PbrChannelLayout,
    limits: DecodeLimits,
    max_output_bytes: usize,
    keep_smaller_source: bool,
}

impl PackPbrChannels {
    /// Creates a pass for `layout` with default per-image limits and a 512 MiB output budget.
    pub fn new(layout: PbrChannelLayout) -> Self {
        Self {
            layout,
            limits: DecodeLimits::default(),
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            keep_smaller_source: false,
        }
    }

    /// Creates a pass that writes RGB8 occlusion, roughness, and metallic maps.
    pub fn orm() -> Self {
        Self::new(PbrChannelLayout::Orm)
    }

    /// Creates a pass that writes RGBA8 metallic and smoothness maps for Unity.
    pub fn unity_metallic_smoothness() -> Self {
        Self::new(PbrChannelLayout::UnityMetallicSmoothness)
    }

    /// Sets the limits for each decoded source image and the packed dimensions.
    #[must_use]
    pub fn with_limits(mut self, limits: DecodeLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets the total encoded bytes allowed for new maps in one run.
    #[must_use]
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    /// Keeps already glTF-compatible encoded ORM source images when repacking into lossless PNG
    /// would not reduce their combined encoded byte size.
    #[must_use]
    pub fn with_keep_smaller_source(mut self, enabled: bool) -> Self {
        self.keep_smaller_source = enabled;
        self
    }

    fn pack_png(
        &self,
        scene: &Scene,
        key: PackKey,
        remaining: &mut usize,
        context: &PassContext<'_>,
    ) -> Result<Option<SharedBytes>, PostProcessError> {
        let mut decoded = Vec::new();
        decoded.try_reserve_exact(key.sources.len())?;
        let (mut width, mut height) = (0, 0);
        for source in key.sources.into_iter().flatten() {
            if decoded.iter().any(|(id, _)| *id == source.image) {
                continue;
            }
            let Some(rgba) =
                png_encode::decode_source(&scene[source.image].data, self.limits, context)?
            else {
                return Ok(None);
            };
            width = width.max(rgba.dimensions.width);
            height = height.max(rgba.dimensions.height);
            decoded.push((source.image, rgba));
        }
        let dimensions = self.limits.dimensions(width, height)?;
        let sample = |input, lane, default| ChannelSource::new(&decoded, input, lane, default);
        let [mr, metallic, roughness, occlusion] = key.sources;
        let occlusion = sample(occlusion, 0, 255)?;
        let metallic = sample(metallic.or(mr), 0, 255)?;
        let roughness = if roughness.is_some() {
            sample(roughness, 0, key.roughness_default)?
        } else {
            sample(mr, 1, key.roughness_default)?
        };
        let color = match self.layout {
            PbrChannelLayout::Orm => png::ColorType::Rgb,
            PbrChannelLayout::UnityMetallicSmoothness => png::ColorType::Rgba,
        };
        let (width, height) = (width as usize, height as usize);
        let bytes =
            png_encode::encode_rows(dimensions, color, remaining, context, |row_index, row| {
                let metallic = metallic.row(row_index, height);
                let roughness = roughness.row(row_index, height);
                match self.layout {
                    PbrChannelLayout::Orm => {
                        let occlusion = occlusion.row(row_index, height);
                        for (column, pixel) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                            *pixel = [
                                occlusion.sample(column, width),
                                roughness.sample(column, width),
                                metallic.sample(column, width),
                            ];
                        }
                    }
                    PbrChannelLayout::UnityMetallicSmoothness => {
                        for (column, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            *pixel = [
                                metallic.sample(column, width),
                                0,
                                0,
                                255 - roughness.sample(column, width),
                            ];
                        }
                    }
                }
            })?;
        Ok(Some(bytes))
    }

    fn updated_bindings(
        &self,
        material: &Material,
        primary: TextureBinding,
        packed: TextureId,
        context: &PassContext<'_>,
    ) -> Result<Vec<TextureBinding>, PostProcessError> {
        let mut updated = Vec::new();
        let unity = self.layout == PbrChannelLayout::UnityMetallicSmoothness;
        updated.try_reserve_exact(material.bindings.len() + usize::from(unity))?;
        let new_binding = |role, swizzle| {
            let mut binding = TextureBinding::new(role, packed);
            binding.uv_set = primary.uv_set;
            binding.transform = primary.transform;
            binding.swizzle = swizzle;
            binding
        };
        let mut wrote_pbr = false;
        for &binding in &material.bindings {
            context.check_cancelled()?;
            match self.layout.slot(binding.role) {
                None => updated.push(binding),
                Some(OCCLUSION) => {
                    let mut ao = binding;
                    ao.texture = packed;
                    ao.swizzle = Swizzle::RED;
                    updated.push(ao);
                }
                Some(_) if !wrote_pbr => {
                    if unity {
                        updated.push(new_binding(TextureRole::Metallic, Swizzle::RED));
                        updated.push(new_binding(TextureRole::Glossiness, Swizzle::ALPHA));
                    } else {
                        updated.push(new_binding(
                            TextureRole::MetallicRoughness,
                            Swizzle::BLUE_GREEN,
                        ));
                    }
                    wrote_pbr = true;
                }
                Some(_) => {}
            }
        }
        Ok(updated)
    }
}

impl PostProcessPass for PackPbrChannels {
    fn name(&self) -> &'static str {
        "pack_pbr_channels"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let mut remaining = self.max_output_bytes;
        let mut images = Vec::new();
        let mut textures = Vec::new();
        let mut materials = Vec::new();
        let mut packed_images = HashMap::new();
        let mut packed_textures = HashMap::new();
        'material: for (index, material) in scene.materials.iter().enumerate() {
            context.check_cancelled()?;
            let mut bindings = [None; 4];
            for &binding in &material.bindings {
                context.check_cancelled()?;
                let Some(slot) = self.layout.slot(binding.role) else {
                    continue;
                };
                if bindings[slot].is_some() || binding.blend_op != TextureBlendOp::Replace {
                    context.warn_with_code(
                        self.name(),
                        "image.pbr_pack_skipped_layered",
                        format!("material {index} has layered PBR texture bindings"),
                    );
                    continue 'material;
                }
                bindings[slot] = Some(binding);
            }
            let Some(primary) = bindings.into_iter().flatten().next() else {
                continue;
            };
            let mut key = PackKey {
                sources: [None; 4],
                roughness_default: 255,
            };
            for (source, binding) in key.sources.iter_mut().zip(bindings) {
                let Some(binding) = binding else { continue };
                let texture = scene
                    .texture(binding.texture)
                    .filter(|texture| scene.image(texture.image).is_some())
                    .ok_or_else(|| {
                        PostProcessError::invalid(format!(
                            "material {index} refers to a missing PBR texture or image"
                        ))
                    })?;
                *source = Some(PackInput {
                    image: texture.image,
                    swizzle: binding.swizzle,
                });
            }
            if self.layout == PbrChannelLayout::Orm && key.is_orm() {
                continue;
            }
            if bindings.iter().flatten().any(|binding| {
                binding.uv_set != primary.uv_set || binding.transform != primary.transform
            }) {
                context.warn_with_code(
                    self.name(),
                    "image.pbr_pack_skipped_uv_mismatch",
                    format!("material {index} has PBR texture bindings with different UV sets or transforms"),
                );
                continue;
            }
            if self.layout == PbrChannelLayout::UnityMetallicSmoothness
                && key.sources[METALLIC_ROUGHNESS].is_none()
                && key.sources[ROUGHNESS].is_none()
            {
                let roughness = material
                    .pbr_metallic_roughness
                    .map_or(1.0, |pbr| pbr.roughness);
                key.roughness_default = (roughness.clamp(0.0, 1.0) * 255.0).round() as u8;
            }

            let image = if let Some(&image) = packed_images.get(&key) {
                image
            } else {
                let budget_before = remaining;
                let Some(bytes) = self.pack_png(scene, key, &mut remaining, context)? else {
                    context.warn_with_code(
                        self.name(),
                        "image.pbr_pack_skipped_unsupported",
                        format!(
                            "material {index} has an unsupported or external PBR texture source"
                        ),
                    );
                    continue;
                };
                if self.keep_smaller_source
                    && self.layout == PbrChannelLayout::Orm
                    && let Some(source_bytes) = key.gltf_compatible_source_bytes(scene)
                    && bytes.len() >= source_bytes
                {
                    remaining = budget_before;
                    continue;
                }
                let id = ImageId::try_from(scene.images.len() + images.len()).map_err(|_| {
                    PostProcessError::invalid("packed image ID exceeds the scene arena")
                })?;
                images.try_reserve(1)?;
                packed_images.try_reserve(1)?;
                images.push(Image::new(ImageData::Encoded {
                    bytes,
                    media_type: Some("image/png".into()),
                    uri: None,
                }));
                packed_images.insert(key, id);
                id
            };

            let sampler = scene[primary.texture].sampler;
            let texture = if let Some(&texture) = packed_textures.get(&(image, sampler)) {
                texture
            } else {
                let id =
                    TextureId::try_from(scene.textures.len() + textures.len()).map_err(|_| {
                        PostProcessError::invalid("packed texture ID exceeds the scene arena")
                    })?;
                textures.try_reserve(1)?;
                packed_textures.try_reserve(1)?;
                let mut texture = Texture::new(image);
                texture.sampler = sampler;
                textures.push(texture);
                packed_textures.insert((image, sampler), id);
                id
            };
            materials.try_reserve(1)?;
            materials.push((
                index,
                self.updated_bindings(material, primary, texture, context)?,
            ));
        }

        scene.images.try_reserve(images.len())?;
        scene.textures.try_reserve(textures.len())?;
        context.check_cancelled()?;
        scene.images.extend(images);
        scene.textures.extend(textures);
        for (index, bindings) in materials {
            scene.materials[index].bindings = bindings;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PackInput {
    image: ImageId,
    swizzle: Swizzle,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PackKey {
    sources: [Option<PackInput>; 4],
    roughness_default: u8,
}

impl PackKey {
    fn is_orm(self) -> bool {
        let [Some(mr), None, None, occlusion] = self.sources else {
            return false;
        };
        mr.swizzle == Swizzle::BLUE_GREEN
            && occlusion.is_none_or(|ao| ao.image == mr.image && ao.swizzle == Swizzle::RED)
    }

    fn gltf_compatible_source_bytes(self, scene: &Scene) -> Option<usize> {
        let [Some(mr), None, None, occlusion] = self.sources else {
            return None;
        };
        if mr.swizzle != Swizzle::BLUE_GREEN
            || occlusion.is_some_and(|ao| ao.swizzle != Swizzle::RED)
        {
            return None;
        }
        let mut total = 0usize;
        let mut seen = Vec::new();
        for input in [Some(mr), occlusion].into_iter().flatten() {
            if seen.contains(&input.image) {
                continue;
            }
            seen.push(input.image);
            let ImageData::Encoded {
                bytes,
                media_type,
                uri,
            } = &scene[input.image].data
            else {
                return None;
            };
            let format =
                crate::raster::Format::detect(bytes, media_type.as_deref(), uri.as_deref())?;
            if !matches!(
                format,
                crate::raster::Format::Png
                    | crate::raster::Format::Jpeg
                    | crate::raster::Format::WebP
            ) {
                return None;
            }
            total = total.checked_add(bytes.len())?;
        }
        Some(total)
    }
}

#[derive(Clone, Copy)]
enum ChannelSource<'a> {
    Constant(u8),
    Pixels { rgba: &'a Rgba<'a>, channel: usize },
}

impl<'a> ChannelSource<'a> {
    fn new(
        decoded: &'a [(ImageId, Rgba<'a>)],
        input: Option<PackInput>,
        lane: usize,
        default: u8,
    ) -> Result<Self, PostProcessError> {
        let Some(input) = input else {
            return Ok(Self::Constant(default));
        };
        let channel = input.swizzle.as_slice().get(lane).copied().ok_or_else(|| {
            PostProcessError::invalid("PBR texture binding is missing a required swizzle lane")
        })?;
        Ok(match channel_index(channel) {
            Some(channel) => {
                let (_, rgba) = decoded
                    .iter()
                    .find(|(id, _)| *id == input.image)
                    .expect("each pack input was decoded");
                Self::Pixels { rgba, channel }
            }
            None => Self::Constant(if channel == TextureChannel::One {
                255
            } else {
                0
            }),
        })
    }

    fn row(self, index: usize, target_height: usize) -> ChannelRow<'a> {
        match self {
            Self::Constant(value) => ChannelRow::Constant(value),
            Self::Pixels { rgba, channel } => {
                let width = rgba.dimensions.width as usize;
                let source_index = nearest(index, rgba.dimensions.height as usize, target_height);
                let row = &rgba.bytes.as_chunks::<4>().0[source_index * width..][..width];
                ChannelRow::Pixels { row, channel }
            }
        }
    }
}

enum ChannelRow<'a> {
    Constant(u8),
    Pixels { row: &'a [[u8; 4]], channel: usize },
}

impl ChannelRow<'_> {
    fn sample(&self, column: usize, target_width: usize) -> u8 {
        match self {
            Self::Constant(value) => *value,
            Self::Pixels { row, channel } => {
                row[nearest(column, row.len(), target_width)][*channel]
            }
        }
    }
}

/// Maps the center of an output texel back to the same UV domain in the source.
fn nearest(index: usize, source: usize, target: usize) -> usize {
    if source == target {
        return index;
    }
    ((index as u64 * source as u64 + source as u64 / 2) / target as u64) as usize
}
