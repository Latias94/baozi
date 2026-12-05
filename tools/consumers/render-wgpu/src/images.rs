use std::collections::HashMap;

use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::scene::{
    ColorInterpretation, ImageId, MipmapFilter, Sampler, SamplerId, TexelFilter,
    TextureAddressMode, TextureBinding, TextureChannel, TextureChannelSwizzle, TextureRole,
};
use baozi::{CancellationToken, Scene};
use image::{ImageBuffer, Rgba32FImage, RgbaImage, imageops::FilterType};

use crate::{Error, RenderMode, Result};

const MAX_IMAGE_DIMENSION: u32 = 4096;
type ViewKey = (ImageId, bool, bool, Option<TextureChannelSwizzle>);

pub(crate) struct Images<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    mode: RenderMode,
    views: HashMap<ViewKey, wgpu::TextureView>,
    samplers: HashMap<Option<SamplerId>, wgpu::Sampler>,
    blank: wgpu::TextureView,
    default_sampler: wgpu::Sampler,
}

impl<'a> Images<'a> {
    pub fn new(device: &'a wgpu::Device, queue: &'a wgpu::Queue, mode: RenderMode) -> Self {
        let blank = upload(device, queue, (1, 1), &[255; 4], false, false);
        Self {
            device,
            queue,
            mode,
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
        let albedo = self.mode == RenderMode::UnlitAlbedo;
        let mips = !albedo && sampler.mipmap != MipmapFilter::None;
        // Color transfer applies to the mapped RGB lanes. Mapped alpha stays linear.
        let swizzle = matches!(binding.role, TextureRole::BaseColor | TextureRole::Diffuse)
            .then_some(binding.swizzle);
        let key = (texture.image, srgb, mips, swizzle);
        let view = match self.views.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let max = self
                    .device
                    .limits()
                    .max_texture_dimension_2d
                    .min(MAX_IMAGE_DIMENSION);
                let limits = DecodeLimits::default().with_max_dimension(max);
                let image =
                    decode_image_rgba8(&scene[texture.image], limits, &CancellationToken::new())
                        .map_err(|error| {
                            Error::Scene(format!("image {}: {error}", texture.image.0))
                        })?;
                let mut pixels = image.bytes.into_vec();
                if let Some(swizzle) = swizzle.filter(|&value| value != TextureChannelSwizzle::RGBA)
                {
                    swizzle_before_transfer(&mut pixels, swizzle);
                }
                entry
                    .insert(upload(
                        self.device,
                        self.queue,
                        (image.width, image.height),
                        &pixels,
                        srgb,
                        mips,
                    ))
                    .clone()
            }
        };
        let sampler = match self.samplers.entry(texture.sampler) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut comparison;
                let sampler = if albedo {
                    comparison = sampler.clone();
                    comparison.minification = comparison.magnification;
                    comparison.mipmap = MipmapFilter::None;
                    &comparison
                } else {
                    sampler
                };
                entry
                    .insert(self.device.create_sampler(&sampler_descriptor(sampler)?))
                    .clone()
            }
        };
        Ok((view, sampler))
    }
}

fn swizzle_before_transfer(pixels: &mut [u8], swizzle: TextureChannelSwizzle) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let source = *pixel;
        *pixel = [255; 4];
        for (lane, channel) in pixel.iter_mut().zip(swizzle.as_slice()) {
            *lane = match channel {
                TextureChannel::Red => source[0],
                TextureChannel::Green => source[1],
                TextureChannel::Blue => source[2],
                TextureChannel::Alpha => source[3],
                TextureChannel::Zero => 0,
                TextureChannel::One => 255,
            };
        }
    }
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    dimensions: (u32, u32),
    pixels: &[u8],
    srgb: bool,
    mips: bool,
) -> wgpu::TextureView {
    let size = extent(dimensions.0, dimensions.1);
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
        texture_binding_view_dimension: None,
    });
    let mut next: Option<RgbaImage> = None;
    for level in 0..levels {
        let ((width, height), pixels) = next.as_ref().map_or((dimensions, pixels), |mip| {
            (mip.dimensions(), mip.as_raw().as_slice())
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            extent(width, height),
        );
        if level + 1 < levels {
            let view = ImageBuffer::from_raw(width, height, pixels).expect("decoded RGBA8 pixels");
            next = Some(resize(&view, srgb));
        }
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn resize(image: &ImageBuffer<image::Rgba<u8>, &[u8]>, srgb: bool) -> RgbaImage {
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
                } else {
                    ColorInterpretation::srgb_to_linear_channel(value)
                }
            }))
        });
        let filtered = image::imageops::resize(&linear, width, height, FilterType::Triangle);
        image::ImageBuffer::from_fn(width, height, |col, row| {
            image::Rgba(std::array::from_fn(|lane| {
                let value = filtered.get_pixel(col, row).0[lane];
                let encoded = if lane == 3 {
                    value
                } else {
                    ColorInterpretation::linear_to_srgb_channel(value)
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
        TexelFilter::Nearest => Ok(wgpu::FilterMode::Nearest),
        TexelFilter::Linear => Ok(wgpu::FilterMode::Linear),
        _ => Err(Error::Scene("unsupported texel filter".into())),
    };
    let mipmap_filter = match state.mipmap {
        MipmapFilter::Linear => wgpu::MipmapFilterMode::Linear,
        MipmapFilter::None | MipmapFilter::Nearest => wgpu::MipmapFilterMode::Nearest,
        _ => return Err(Error::Scene("unsupported mipmap filter".into())),
    };
    Ok(wgpu::SamplerDescriptor {
        address_mode_u: address(state.address_u)?,
        address_mode_v: address(state.address_v)?,
        mag_filter: filter(state.magnification)?,
        min_filter: filter(state.minification)?,
        mipmap_filter,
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
