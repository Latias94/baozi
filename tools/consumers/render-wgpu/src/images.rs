use std::{collections::HashMap, io::Cursor};

use baozi::Scene;
use baozi::scene::{
    ColorInterpretation, ImageData, ImageId, MipmapFilter, PixelFormat, Sampler, SamplerId,
    TexelFilter, TextureAddressMode, TextureBinding,
};
use image::{ImageFormat, ImageReader, Rgba32FImage, RgbaImage, imageops::FilterType};

use crate::{Error, Result};

const MAX_IMAGE_DIMENSION: u32 = 4096;

pub(crate) struct Images<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    views: HashMap<(ImageId, bool, bool), wgpu::TextureView>,
    samplers: HashMap<Option<SamplerId>, wgpu::Sampler>,
    blank: wgpu::TextureView,
    default_sampler: wgpu::Sampler,
}

impl<'a> Images<'a> {
    pub fn new(device: &'a wgpu::Device, queue: &'a wgpu::Queue) -> Self {
        let blank = upload(
            device,
            queue,
            &RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])),
            false,
            false,
        );
        Self {
            device,
            queue,
            views: HashMap::new(),
            samplers: HashMap::new(),
            blank,
            default_sampler: device.create_sampler(&wgpu::SamplerDescriptor::default()),
        }
    }

    pub fn get(
        &mut self,
        scene: &Scene,
        binding: Option<&TextureBinding>,
    ) -> Result<(wgpu::TextureView, wgpu::Sampler)> {
        let Some(binding) = binding else {
            return Ok((self.blank.clone(), self.default_sampler.clone()));
        };
        let texture = &scene[binding.texture];
        let default = Sampler::default();
        let sampler = texture.sampler.map_or(&default, |id| &scene[id]);
        let srgb = binding.color_interpretation == ColorInterpretation::SrgbColor;
        let mips = sampler.mipmap != MipmapFilter::None;
        let key = (texture.image, srgb, mips);
        let view = match self.views.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let max = self
                    .device
                    .limits()
                    .max_texture_dimension_2d
                    .min(MAX_IMAGE_DIMENSION);
                let image = decode(&scene[texture.image].data, max)?;
                entry
                    .insert(upload(self.device, self.queue, &image, srgb, mips))
                    .clone()
            }
        };
        let sampler = match self.samplers.entry(texture.sampler) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => entry
                .insert(self.device.create_sampler(&sampler_descriptor(sampler)?))
                .clone(),
        };
        Ok((view, sampler))
    }
}

fn decode(data: &ImageData, max: u32) -> Result<RgbaImage> {
    let dimensions = |width, height| {
        if width == 0 || height == 0 || width > max || height > max {
            Err(Error::Scene(format!(
                "image {width}×{height} exceeds the nonempty {max}×{max} texture profile"
            )))
        } else {
            Ok(())
        }
    };
    match data {
        ImageData::Encoded { bytes, .. } => {
            let mut reader = ImageReader::new(Cursor::new(bytes.as_ref()))
                .with_guessed_format()
                .map_err(image::ImageError::IoError)?;
            if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)) {
                return Err(Error::Scene("renderer supports encoded PNG or JPEG".into()));
            }
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(max);
            limits.max_image_height = Some(max);
            limits.max_alloc = Some(128 * 1024 * 1024);
            reader.limits(limits);
            let decoded = reader.decode()?;
            dimensions(decoded.width(), decoded.height())?;
            Ok(decoded.into_rgba8())
        }
        ImageData::Pixels {
            width,
            height,
            format,
            bytes,
        } => {
            dimensions(*width, *height)?;
            let rgba = match format {
                PixelFormat::Rgba8 => bytes.to_vec(),
                PixelFormat::Rgb8 => bytes
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|&[red, green, blue]| [red, green, blue, 255])
                    .collect(),
                PixelFormat::Rg8 => bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .flat_map(|&[red, green]| [red, green, 0, 255])
                    .collect(),
                PixelFormat::R8 => bytes.iter().flat_map(|&red| [red, 0, 0, 255]).collect(),
                _ => {
                    return Err(Error::Scene(
                        "renderer supports only 8-bit raw image channels".into(),
                    ));
                }
            };
            RgbaImage::from_raw(*width, *height, rgba)
                .ok_or_else(|| Error::Scene("invalid raw pixel length".into()))
        }
        ImageData::External { uri, .. } => {
            Err(Error::Scene(format!("scene did not resolve image {uri}")))
        }
    }
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &RgbaImage,
    srgb: bool,
    mips: bool,
) -> wgpu::TextureView {
    let size = extent(image.width(), image.height());
    let levels = if mips {
        size.max_mips(wgpu::TextureDimension::D2)
    } else {
        1
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Baozi material image"),
        size,
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut next: Option<RgbaImage> = None;
    for level in 0..levels {
        let mip = next.as_ref().unwrap_or(image);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            mip.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * mip.width()),
                rows_per_image: Some(mip.height()),
            },
            extent(mip.width(), mip.height()),
        );
        if level + 1 < levels {
            next = Some(resize(mip, srgb));
        }
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn resize(image: &RgbaImage, srgb: bool) -> RgbaImage {
    let width = (image.width() / 2).max(1);
    let height = (image.height() / 2).max(1);
    if srgb {
        // imageops::resize operates on channel values, so linearize color before filtering.
        let linear = Rgba32FImage::from_fn(image.width(), image.height(), |col, row| {
            let pixel = image.get_pixel(col, row).0;
            image::Rgba(std::array::from_fn(|lane| {
                let value = f32::from(pixel[lane]) / 255.0;
                if lane == 3 {
                    value
                } else if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            }))
        });
        let filtered = image::imageops::resize(&linear, width, height, FilterType::Triangle);
        image::ImageBuffer::from_fn(width, height, |col, row| {
            image::Rgba(std::array::from_fn(|lane| {
                let value = filtered.get_pixel(col, row).0[lane];
                let encoded = if lane == 3 {
                    value
                } else if value <= 0.0031308 {
                    12.92 * value
                } else {
                    1.055 * value.powf(1.0 / 2.4) - 0.055
                };
                (255.0 * encoded.clamp(0.0, 1.0)).round() as u8
            }))
        })
    } else {
        image::imageops::resize(image, width, height, FilterType::Triangle)
    }
}

fn sampler_descriptor(state: &Sampler) -> Result<wgpu::SamplerDescriptor<'static>> {
    let address = |mode| match mode {
        TextureAddressMode::Repeat => Ok(wgpu::AddressMode::Repeat),
        TextureAddressMode::MirroredRepeat => Ok(wgpu::AddressMode::MirrorRepeat),
        TextureAddressMode::ClampToEdge => Ok(wgpu::AddressMode::ClampToEdge),
        _ => Err(Error::Scene(format!(
            "unsupported texture address mode {mode:?}"
        ))),
    };
    let filter = |filter| match filter {
        TexelFilter::Nearest => wgpu::FilterMode::Nearest,
        TexelFilter::Linear => wgpu::FilterMode::Linear,
    };
    Ok(wgpu::SamplerDescriptor {
        address_mode_u: address(state.address_u)?,
        address_mode_v: address(state.address_v)?,
        mag_filter: filter(state.magnification),
        min_filter: filter(state.minification),
        mipmap_filter: if state.mipmap == MipmapFilter::Linear {
            wgpu::MipmapFilterMode::Linear
        } else {
            wgpu::MipmapFilterMode::Nearest
        },
        ..Default::default()
    })
}

pub(crate) fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
