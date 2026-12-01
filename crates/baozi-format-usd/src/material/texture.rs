use baozi_core::SharedBytes;
use std::collections::{HashMap, hash_map::Entry};

use baozi_core::{
    ColorInterpretation, Image, ImageData, ImageId, MipmapFilter, Primitive, Sampler, SamplerId,
    Scene, TexelFilter, Texture, TextureAddressMode, TextureBinding, TextureBlendOp,
    TextureChannel, TextureChannelSwizzle, TextureId, TextureRole,
};
use baozi_import::{
    AssetPath, DecodeBudget, ImageLoadPolicy, ImportError, ImportErrorKind, ImportMode, IoError,
};

use crate::copy_text;
use crate::layer::{Value, push};

use super::{
    image::{Access, ImageInfo, address, read_inline, reference_uri},
    network::{Coordinates, Network, Port},
    reserve_entry,
};

#[derive(Clone, Copy)]
pub(super) enum Output {
    Rgb,
    Scalar(usize),
    MaterialXRgb,
    RedRgb,
}

impl Output {
    pub(super) fn from_port(name: &str, color: bool) -> Option<Self> {
        match (color, name) {
            (true, "outputs:rgb") => Some(Self::Rgb),
            (false, "outputs:r") => Some(Self::Scalar(0)),
            (false, "outputs:g") => Some(Self::Scalar(1)),
            (false, "outputs:b") => Some(Self::Scalar(2)),
            (false, "outputs:a") => Some(Self::Scalar(3)),
            _ => None,
        }
    }

    fn select<T: Copy>(self, lanes: [T; 4]) -> [T; 3] {
        match self {
            Self::Rgb | Self::MaterialXRgb => [lanes[0], lanes[1], lanes[2]],
            Self::RedRgb => [lanes[0]; 3],
            Self::Scalar(lane) => [lanes[lane]; 3],
        }
    }

    fn swizzle(self, info: ImageInfo) -> TextureChannelSwizzle {
        use TextureChannel::{Alpha, Blue, Green, Red, Zero};
        let gray = info.grayscale.unwrap_or(false);
        match self {
            Self::Rgb if gray => TextureChannelSwizzle::Three([Red; 3]),
            // MaterialX reads the first N file channels and pads missing ones with zero.
            Self::MaterialXRgb if gray => TextureChannelSwizzle::Three([
                Red,
                if info.grayscale_alpha { Alpha } else { Zero },
                Zero,
            ]),
            Self::Rgb | Self::MaterialXRgb => TextureChannelSwizzle::RGB,
            Self::RedRgb => TextureChannelSwizzle::Three([Red; 3]),
            Self::Scalar(lane) => {
                let lane = if gray && lane < 3 { 0 } else { lane };
                TextureChannelSwizzle::One([[Red, Green, Blue, Alpha][lane]])
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum SourceColor {
    Auto,
    Raw,
    Srgb,
}

#[derive(Clone, Copy)]
pub(super) struct ImageSource<'a> {
    pub(super) node: usize,
    pub(super) reference: &'a str,
    pub(super) origin: Option<&'a AssetPath>,
    pub(super) coordinates: Coordinates,
    pub(super) color: SourceColor,
    pub(super) wrap: [Option<TextureAddressMode>; 2],
    pub(super) filter: TexelFilter,
}

#[derive(Clone, Copy)]
pub(super) struct Sample<'a> {
    pub(super) source: ImageSource<'a>,
    pub(super) role: TextureRole,
    pub(super) output: Output,
    pub(super) strength: f32,
    pub(super) factor: [f32; 3],
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct SampleKey {
    source: usize,
    uv_set: u32,
    constant_uv: bool,
}

impl<'layer> Sample<'layer> {
    pub(super) fn read(
        port: Port<'layer>,
        role: TextureRole,
        output: Output,
        primitive: &Primitive,
        network: &mut Network<'_, 'layer, '_, '_>,
    ) -> Result<([f32; 3], Option<Self>), ImportError> {
        let node = port.node;
        let scale = network.tuple(node, "inputs:scale", [1.0; 4])?;
        let bias = network.tuple(node, "inputs:bias", [0.0; 4])?;
        let fallback = network.tuple(node, "inputs:fallback", [0.0, 0.0, 0.0, 1.0])?;
        let fallback = output.select(std::array::from_fn(|lane| {
            (f64::from(fallback[lane]) * f64::from(scale[lane]) + f64::from(bias[lane])) as f32
        }));
        if !fallback.into_iter().all(f32::is_finite) {
            return Err(network.invalid(
                node,
                "inputs:fallback",
                "adjusted texture fallback exceeds the scene range",
            ));
        }
        let scale = output.select(scale);
        let bias = output.select(bias);
        if scale == [0.0; 3] || network.ctx.image_load_policy() == ImageLoadPolicy::Skip {
            return Ok((fallback, None));
        }
        let (reference, origin) = match network.constant(node, "inputs:file")? {
            Some(Value::Asset(reference)) => (reference.as_ref(), None),
            Some(Value::AnchoredAsset(reference)) => {
                (reference.0.as_ref(), Some(reference.1.as_ref()))
            }
            None => ("", None),
            _ => return Err(network.invalid(node, "inputs:file", "expected an asset path")),
        };
        if reference.is_empty() {
            return Ok((fallback, None));
        }
        if reference.contains("<UDIM>") {
            network.loss(
                node,
                "usd.texture_asset",
                "inputs:file",
                "UDIM tiled images are unsupported",
            )?;
            return Ok((fallback, None));
        }
        let Some(coordinates) = network.coordinates(node, primitive)? else {
            return Ok((fallback, None));
        };
        // Normal bindings already decode signed samples. Occlusion strength blends from one.
        let neutral = [1.0; 3];
        let parameters = match role {
            TextureRole::Normal if scale == [2.0; 3] && bias == [-1.0; 3] => Some((neutral, 1.0)),
            TextureRole::Occlusion if unit(scale[0]) && bias[0] == 1.0 - scale[0] => {
                Some((neutral, scale[0]))
            }
            TextureRole::Displacement if bias[0] == 0.0 => Some((neutral, scale[0])),
            TextureRole::Emissive
                if bias == [0.0; 3] && scale.into_iter().all(|value| value >= 0.0) =>
            {
                Some((scale, 1.0))
            }
            TextureRole::Normal | TextureRole::Occlusion | TextureRole::Displacement => None,
            _ if bias == [0.0; 3] && scale.into_iter().all(unit) => Some((scale, 1.0)),
            _ => None,
        };
        let Some((factor, strength)) = parameters else {
            network.loss(
                node,
                "usd.texture_scale_bias",
                port.name,
                "selected scale and bias cannot be represented for this texture role",
            )?;
            return Ok((fallback, None));
        };
        let color_space = if matches!(output, Output::Scalar(3)) {
            "raw"
        } else {
            network.text(node, "inputs:sourceColorSpace", "auto")?
        };
        let color = match color_space {
            "auto" => SourceColor::Auto,
            "raw" => SourceColor::Raw,
            "sRGB" => SourceColor::Srgb,
            other => {
                network.loss(
                    node,
                    "usd.texture_color_space",
                    "inputs:sourceColorSpace",
                    format_args!("unsupported source color space {other:?}"),
                )?;
                return Ok((fallback, None));
            }
        };
        let mut wrap = [None; 2];
        for (axis, name) in ["inputs:wrapS", "inputs:wrapT"].into_iter().enumerate() {
            let value = network.text(node, name, "useMetadata")?;
            wrap[axis] = address(value);
            if wrap[axis].is_none() && value != "useMetadata" {
                network.loss(
                    node,
                    "usd.texture_wrap",
                    name,
                    format_args!("unsupported wrap mode {value:?}"),
                )?;
            }
        }
        Ok((
            fallback,
            Some(Self {
                source: ImageSource {
                    node,
                    reference,
                    origin,
                    coordinates,
                    color,
                    wrap,
                    filter: TexelFilter::Linear,
                },
                role,
                output,
                strength,
                factor,
            }),
        ))
    }

    pub(super) fn key(self) -> SampleKey {
        SampleKey {
            source: self.source.node,
            uv_set: self.source.coordinates.set,
            constant_uv: self.source.coordinates.constant,
        }
    }
}

fn unit(value: f32) -> bool {
    (0.0..=1.0).contains(&value)
}

#[derive(Default)]
pub(super) struct Resources {
    assets: HashMap<AssetPath, Option<Asset>>,
    samplers: HashMap<([TextureAddressMode; 2], TexelFilter), SamplerId>,
    textures: HashMap<(ImageId, SamplerId), TextureId>,
}

struct Asset {
    info: ImageInfo,
    image: AssetImage,
}

enum AssetImage {
    Encoded(SharedBytes),
    Reference(String),
    Projected(ImageId),
}

impl Resources {
    pub(super) fn binding(
        &mut self,
        sample: Sample<'_>,
        network: &mut Network<'_, '_, '_, '_>,
        scene: &mut Scene,
        budget: &DecodeBudget,
    ) -> Result<Option<TextureBinding>, ImportError> {
        let source = sample.source;
        let access = Access::for_reference(source.reference, network.ctx);
        let deferred = access == Access::Reference;
        let Some(asset) = self.asset(source, access, network, budget)? else {
            return Ok(None);
        };
        let info = asset.info;
        if !deferred && info.media_type.is_none() {
            network.loss(
                source.node,
                "usd.texture_asset",
                "inputs:file",
                "unsupported texture image format",
            )?;
            return Ok(None);
        }
        let data = !matches!(
            sample.role,
            TextureRole::BaseColor
                | TextureRole::Diffuse
                | TextureRole::SpecularColor
                | TextureRole::SheenColor
                | TextureRole::Emissive
        );
        let uses_rgb = !matches!(sample.output, Output::Scalar(3));
        let color = match (source.color, uses_rgb) {
            (_, false) | (SourceColor::Raw, _) => Some(false),
            (SourceColor::Srgb, _) => Some(true),
            (SourceColor::Auto, _) if deferred => Some(!data),
            (SourceColor::Auto, _) => info.srgb,
        };
        let interpretation = match (data, color) {
            (true, Some(false)) => ColorInterpretation::Data,
            (false, Some(false)) => ColorInterpretation::LinearColor,
            (false, Some(true)) => ColorInterpretation::SrgbColor,
            (true, Some(true)) => {
                network.loss(
                    source.node,
                    "usd.texture_color_space",
                    "inputs:sourceColorSpace",
                    "sRGB transfer on a data channel cannot be represented",
                )?;
                return Ok(None);
            }
            (_, None) => {
                network.loss(
                    source.node,
                    "usd.texture_color_space",
                    "inputs:sourceColorSpace",
                    "auto color interpretation cannot be determined for this image",
                )?;
                return Ok(None);
            }
        };
        if !deferred && uses_rgb && info.grayscale.is_none() {
            network.loss(
                source.node,
                "usd.texture_channels",
                "inputs:file",
                "image channel layout is outside this texture profile",
            )?;
            return Ok(None);
        }
        let mut wraps = [TextureAddressMode::ClampToBorder; 2];
        for (axis, name) in ["inputs:wrapS", "inputs:wrapT"].into_iter().enumerate() {
            if let Some(mode) = source.wrap[axis].or(info.wrap[axis]) {
                wraps[axis] = mode;
            } else if !deferred {
                network.loss(
                    source.node,
                    "usd.texture_wrap",
                    name,
                    "image wrap metadata cannot be interpreted",
                )?;
            }
        }
        let image = if let AssetImage::Projected(image) = &asset.image {
            *image
        } else {
            let id = ImageId::try_from(scene.images.len()).map_err(|_| {
                network.invalid(source.node, "inputs:file", "image index exceeds u32")
            })?;
            let media_type = info
                .media_type
                .map(|value| copy_text(value, network.ctx))
                .transpose()?;
            let data = match std::mem::replace(&mut asset.image, AssetImage::Projected(id)) {
                AssetImage::Encoded(bytes) => ImageData::Encoded {
                    bytes,
                    media_type,
                    uri: (access == Access::Load)
                        .then(|| copy_text(source.reference, network.ctx))
                        .transpose()?,
                },
                AssetImage::Reference(uri) => ImageData::External { uri, media_type },
                AssetImage::Projected(_) => unreachable!(),
            };
            push(&mut scene.images, Image::new(data), budget)?;
            id
        };
        let texture = self.texture(image, wraps, source.filter, scene, budget)?;
        let mut binding = TextureBinding::new(sample.role, texture);
        binding.uv_set = source.coordinates.set;
        binding.transform = source.coordinates.transform;
        binding.strength = sample.strength;
        binding.swizzle = sample.output.swizzle(info);
        binding.color_interpretation = interpretation;
        if sample.factor != [1.0; 3] {
            binding.blend_op = TextureBlendOp::Multiply;
        }
        Ok(Some(binding))
    }

    fn asset(
        &mut self,
        source: ImageSource<'_>,
        access: Access,
        network: &mut Network<'_, '_, '_, '_>,
        budget: &DecodeBudget,
    ) -> Result<Option<&mut Asset>, ImportError> {
        let lenient = network.ctx.mode() == ImportMode::Lenient;
        let files = network
            .files
            .layer(source.origin.unwrap_or(network.files.origin));
        let path = match access.path(source.reference, &files, network.ctx) {
            Ok(path) => path,
            Err(error)
                if lenient
                    && (unavailable(&error)
                        || matches!(error.kind(), ImportErrorKind::InvalidData { .. })) =>
            {
                network.loss(source.node, "usd.texture_asset", "inputs:file", &error)?;
                return Ok(None);
            }
            Err(error) => return Err(error.with_location(network.location())),
        };
        if !self.assets.contains_key(&path) {
            reserve_entry(&mut self.assets, budget, "OpenUSD texture assets")?;
        }
        let value = match self.assets.entry(path) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let value = match read_asset(
                    access,
                    entry.key(),
                    source.reference,
                    &files,
                    network.ctx,
                    budget,
                ) {
                    Ok(asset) => Some(asset),
                    Err(error) if lenient && unavailable(&error) => {
                        network.loss(source.node, "usd.texture_asset", "inputs:file", &error)?;
                        None
                    }
                    Err(error) => return Err(error.with_location(network.location())),
                };
                budget.charge_arrays(&[(entry.key().as_str().len(), 1)])?;
                entry.insert(value)
            }
        };
        Ok(value.as_mut())
    }

    fn texture(
        &mut self,
        image: ImageId,
        wraps: [TextureAddressMode; 2],
        filter: TexelFilter,
        scene: &mut Scene,
        budget: &DecodeBudget,
    ) -> Result<TextureId, ImportError> {
        let sampler = if let Some(&sampler) = self.samplers.get(&(wraps, filter)) {
            sampler
        } else {
            let sampler = SamplerId::try_from(scene.samplers.len())
                .map_err(|_| ImportError::invalid_data("OpenUSD sampler index exceeds u32"))?;
            let mut value = Sampler::default();
            [value.address_u, value.address_v] = wraps;
            value.minification = filter;
            value.magnification = filter;
            if filter == TexelFilter::Nearest {
                value.mipmap = MipmapFilter::Nearest;
            }
            reserve_entry(&mut self.samplers, budget, "OpenUSD texture samplers")?;
            push(&mut scene.samplers, value, budget)?;
            self.samplers.insert((wraps, filter), sampler);
            sampler
        };
        if let Some(&id) = self.textures.get(&(image, sampler)) {
            return Ok(id);
        }
        let id = TextureId::try_from(scene.textures.len())
            .map_err(|_| ImportError::invalid_data("OpenUSD texture index exceeds u32"))?;
        let mut value = Texture::new(image);
        value.sampler = Some(sampler);
        reserve_entry(&mut self.textures, budget, "OpenUSD texture bindings")?;
        push(&mut scene.textures, value, budget)?;
        self.textures.insert((image, sampler), id);
        Ok(id)
    }
}

fn read_asset(
    access: Access,
    path: &AssetPath,
    reference: &str,
    files: &crate::Files<'_>,
    ctx: &mut baozi_import::ImportContext<'_>,
    budget: &DecodeBudget,
) -> Result<Asset, ImportError> {
    let bytes = match access {
        Access::Reference => {
            return Ok(Asset {
                info: ImageInfo::reference(path),
                image: AssetImage::Reference(reference_uri(path, files, ctx)?),
            });
        }
        Access::Inline => read_inline(reference, budget, ctx)?,
        Access::Load => files.read(reference, ctx, |size| {
            if size == 0 {
                return Err(ImportError::invalid_data("OpenUSD texture image is empty"));
            }
            budget.check_image_bytes(size)
        })?,
    };
    budget.count_image_bytes(bytes.len() as u64)?;
    Ok(Asset {
        info: ImageInfo::read(&bytes, ctx)?,
        image: AssetImage::Encoded(bytes),
    })
}

fn unavailable(error: &ImportError) -> bool {
    error.is_not_found() || matches!(error.io_error(), Some(IoError::NoBackend))
}
