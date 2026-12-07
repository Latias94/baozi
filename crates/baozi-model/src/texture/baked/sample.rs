use baozi_core::{
    ColorInterpretation, ImageData, ImageId, PixelFormat, Scene, TexelFilter, TextureAddressMode,
    TextureBinding, TextureChannel,
};

use super::GeneratedTextures;
use crate::error::{ModelError, ModelErrorKind};
use crate::texture::png::StoredPixels;

enum Pixels<'a> {
    Generated(StoredPixels<'a>),
    Decoded {
        size: [usize; 2],
        format: PixelFormat,
        bytes: &'a [u8],
    },
}

pub(crate) struct ImageSample<'a> {
    pixels: Pixels<'a>,
    binding: TextureBinding,
    image: ImageId,
    image_name: Option<&'a str>,
    material_name: Option<&'a str>,
    material_slot: u32,
    address: [TextureAddressMode; 2],
    filter: TexelFilter,
    uv_matrix: [[f64; 2]; 2],
    uv_offset: [f64; 2],
}

impl<'a> ImageSample<'a> {
    pub(crate) fn new(
        binding: TextureBinding,
        scene: &'a Scene,
        generated: &GeneratedTextures,
        material_name: Option<&'a str>,
        material_slot: u32,
    ) -> Result<Self, ModelError> {
        if binding.uv_set != 0 || !binding.is_valid() {
            return Err(invalid(
                "surface source texture must have a valid binding on UV0",
            ));
        }
        let texture = scene
            .textures
            .get(binding.texture.0 as usize)
            .ok_or_else(|| invalid("surface source texture is missing"))?;
        let image = scene
            .images
            .get(texture.image.0 as usize)
            .ok_or_else(|| invalid("surface source image is missing"))?;
        let pixels = match &image.data {
            ImageData::Encoded { bytes, .. } if generated.contains(binding.texture) => {
                Pixels::Generated(
                    StoredPixels::new(bytes)
                        .ok_or_else(|| invalid("generated surface source PNG is invalid"))?,
                )
            }
            ImageData::Pixels {
                width,
                height,
                format,
                bytes,
            } if image.is_valid() => Pixels::Decoded {
                size: [*width as usize, *height as usize],
                format: *format,
                bytes,
            },
            _ => {
                return Err(invalid(
                    "surface baking requires decoded pixels for external images",
                ));
            }
        };
        let sampler = texture
            .sampler
            .and_then(|id| scene.samplers.get(id.0 as usize));
        let (uv_matrix, uv_offset) = binding.transform.to_affine2d();
        Ok(Self {
            pixels,
            binding,
            image: texture.image,
            image_name: image.name.as_deref(),
            material_name,
            material_slot,
            address: sampler.map_or([TextureAddressMode::Repeat; 2], |s| {
                [s.address_u, s.address_v]
            }),
            filter: sampler.map_or(TexelFilter::Linear, |s| s.magnification),
            uv_matrix,
            uv_offset,
        })
    }

    pub(crate) fn binding(&self) -> TextureBinding {
        self.binding
    }

    pub(crate) fn sample(&self, uv: [f64; 2]) -> Result<Option<[f32; 4]>, ModelError> {
        let size = match &self.pixels {
            Pixels::Generated(pixels) => pixels.dimensions(),
            Pixels::Decoded { size, .. } => *size,
        };
        let coordinate = |axis: usize| {
            let [a, b] = self.uv_matrix[axis];
            let uv = a * uv[0] + b * uv[1] + self.uv_offset[axis];
            axis_samples(uv, size[axis], self.address[axis], self.filter)
        };
        let (Some(u), Some(v)) = (coordinate(0), coordinate(1)) else {
            return Ok(None);
        };
        let row = |y| u.interpolate(|x| self.pixel(x, y));
        Ok(Some(v.interpolate(row)?))
    }

    fn pixel(&self, x: Option<usize>, y: Option<usize>) -> Result<[f32; 4], ModelError> {
        let Some((x, y)) = x.zip(y) else {
            return Ok([0.0; 4]);
        };
        let (raw, is_float) = match &self.pixels {
            Pixels::Generated(pixels) => (pixels.pixel(x, y), false),
            Pixels::Decoded {
                size,
                format,
                bytes,
            } => (
                decoded_pixel(*format, bytes, y * size[0] + x),
                format.is_float(),
            ),
        };
        let mut rgba = [1.0; 4];
        for (i, (lane, &channel)) in rgba
            .iter_mut()
            .zip(self.binding.swizzle.as_slice())
            .enumerate()
        {
            let value = match channel {
                TextureChannel::Red => raw[0],
                TextureChannel::Green => raw[1],
                TextureChannel::Blue => raw[2],
                TextureChannel::Alpha => raw[3],
                TextureChannel::Zero => 0.0,
                TextureChannel::One => 1.0,
            };
            // The roles sampled by the baker write normalized BaseColor or ORM.
            if is_float && !(0.0..=1.0).contains(&value) {
                return Err(invalid(format!(
                    "image {} ({:?}) texel ({x}, {y}) channel {channel:?} is outside the finite [0, 1] range for {:?} on material slot {} ({:?})",
                    self.image.0,
                    self.image_name,
                    self.binding.role,
                    self.material_slot,
                    self.material_name,
                )));
            }
            *lane = if i < 3 && self.binding.color_interpretation == ColorInterpretation::SrgbColor
            {
                ColorInterpretation::srgb_to_linear_channel(value)
            } else {
                value
            };
        }
        Ok(rgba)
    }
}

struct AxisSamples {
    first: Option<usize>,
    next: Option<usize>,
    weight: f32,
}

impl AxisSamples {
    fn interpolate(
        &self,
        get: impl Fn(Option<usize>) -> Result<[f32; 4], ModelError>,
    ) -> Result<[f32; 4], ModelError> {
        if self.weight == 1.0 {
            return get(self.next);
        }
        let first = get(self.first)?;
        if self.first == self.next || self.weight == 0.0 {
            return Ok(first);
        }
        let next = get(self.next)?;
        Ok(std::array::from_fn(|i| {
            first[i] + (next[i] - first[i]) * self.weight
        }))
    }
}

fn axis_samples(
    uv: f64,
    count: usize,
    mode: TextureAddressMode,
    filter: TexelFilter,
) -> Option<AxisSamples> {
    use TextureAddressMode::{ClampToBorder, Decal, MirroredRepeat, Repeat};

    let uv = match mode {
        Repeat => uv.rem_euclid(1.0),
        MirroredRepeat => 1.0 - (uv.rem_euclid(2.0) - 1.0).abs(),
        Decal if !(0.0..=1.0).contains(&uv) => return None,
        ClampToBorder => uv.clamp(-1.0, 2.0),
        _ => uv.clamp(0.0, 1.0),
    };
    let index = |n: f64| match mode {
        Repeat => Some(n.rem_euclid(count as f64) as usize),
        ClampToBorder if n < 0.0 || n >= count as f64 => None,
        _ => Some((n.max(0.0) as usize).min(count - 1)),
    };
    if filter == TexelFilter::Nearest {
        let first = index((uv * count as f64).floor());
        return Some(AxisSamples {
            first,
            next: first,
            weight: 0.0,
        });
    }
    let texel = uv * count as f64 - 0.5;
    let base = texel.floor();
    Some(AxisSamples {
        first: index(base),
        next: index(base + 1.0),
        weight: (texel - base) as f32,
    })
}

fn decoded_pixel(format: PixelFormat, bytes: &[u8], index: usize) -> [f32; 4] {
    let stride = format.bytes_per_pixel();
    let pixel = &bytes[index * stride..][..stride];
    let mut rgba = [0.0, 0.0, 0.0, 1.0];
    for (channel, value) in rgba.iter_mut().enumerate().take(format.channels()) {
        *value = match stride / format.channels() {
            1 => f32::from(pixel[channel]) / 255.0,
            2 => {
                f32::from(u16::from_le_bytes(
                    pixel[channel * 2..][..2].try_into().unwrap(),
                )) / 65535.0
            }
            _ => f32::from_le_bytes(pixel[channel * 4..][..4].try_into().unwrap()),
        };
    }
    if format == PixelFormat::Bgra8 {
        rgba.swap(0, 2);
    }
    rgba
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
