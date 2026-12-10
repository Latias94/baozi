use baozi_core::{
    ColorInterpretation, Image, ImageData, ImageId, PixelFormat, Primitive, Scene, TexcoordChannel,
    TexcoordValues, TexelFilter, TextureAddressMode, TextureBinding, TextureChannel,
    TextureChannelSwizzle, UvOrigin,
};

use crate::PostProcessError;

use super::budget::{Buffer, Work, bytes, exhausted};
use super::geometry::{Triangle, interpolate};
use super::{ImageDecoder, ProjectedViewImage};

pub(super) struct ImageCache<'a>(Buffer<'a, Option<ProjectedViewImage>>);

impl<'a> ImageCache<'a> {
    pub fn new(count: usize, work: &'a Work<'_, '_>) -> Result<Self, PostProcessError> {
        let mut images = work.buffer();
        images.reserve(count)?;
        for _ in 0..count {
            work.step()?;
            images.push(None)?;
        }
        Ok(Self(images))
    }

    pub fn decode(
        &mut self,
        id: ImageId,
        image: &Image,
        decoder: Option<&ImageDecoder>,
        work: &Work<'_, '_>,
    ) -> Result<(), PostProcessError> {
        if self.0[id.index()].is_some() {
            return Ok(());
        }
        let decoded = match &image.data {
            ImageData::Pixels {
                width,
                height,
                format: PixelFormat::Rgba8,
                bytes,
            } => ProjectedViewImage::from_rgba8(*width, *height, bytes.clone())?,
            ImageData::Pixels {
                width,
                height,
                format,
                bytes: raw,
            } if matches!(
                format,
                PixelFormat::R8 | PixelFormat::Rg8 | PixelFormat::Rgb8 | PixelFormat::Bgra8
            ) =>
            {
                let len = (*width as usize)
                    .checked_mul(*height as usize)
                    .ok_or_else(|| exhausted("memory"))?;
                let _pixels = work.charge(bytes::<[u8; 4]>(len)?)?;
                if !image.is_valid() {
                    return Err(PostProcessError::invalid(
                        "original material image has invalid pixel data",
                    ));
                }
                let mut output = Vec::new();
                output.try_reserve_exact(len * 4)?;
                let bpp = format.bytes_per_pixel();
                for (index, pixel) in raw.chunks_exact(bpp).enumerate() {
                    if index.is_multiple_of(4096) {
                        work.context.check_cancelled()?;
                    }
                    let rgba = match *format {
                        PixelFormat::R8 => [pixel[0], 0, 0, 255],
                        PixelFormat::Rg8 => [pixel[0], pixel[1], 0, 255],
                        PixelFormat::Rgb8 => [pixel[0], pixel[1], pixel[2], 255],
                        _ => [pixel[2], pixel[1], pixel[0], pixel[3]],
                    };
                    output.extend(rgba);
                }
                ProjectedViewImage::from_rgba8(*width, *height, output.into())?
            }
            ImageData::Encoded { bytes, .. } if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
                let size = bytes
                    .get(16..24)
                    .ok_or_else(|| PostProcessError::invalid("truncated original material PNG"))?;
                let width = u32::from_be_bytes(size[..4].try_into().expect("four bytes"));
                let height = u32::from_be_bytes(size[4..].try_into().expect("four bytes"));
                let pixels = crate::png::decode_rgba8(bytes, work.remaining(), || {
                    work.context.check_cancelled()
                })?;
                ProjectedViewImage::from_rgba8(width, height, pixels.into())?
            }
            _ => {
                let Some(decoder) = decoder else {
                    return Err(PostProcessError::invalid(
                        "original material image needs a decoder for multiview projection",
                    ));
                };
                decoder(image, work.remaining(), work.context)?
            }
        };
        work.charge(decoded.pixels().len())?.retain();
        self.0[id.index()] = Some(decoded);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct TextureSource<'a> {
    channel: &'a TexcoordChannel,
    jacobian: [[f64; 2]; 2],
    translation: [f64; 2],
    flip_v: bool,
    sampling: Sampling<'a>,
}

impl<'a> TextureSource<'a> {
    pub fn new(
        scene: &'a Scene,
        primitive: &'a Primitive,
        binding: &TextureBinding,
        cache: &'a ImageCache<'_>,
    ) -> Option<Self> {
        let texture = scene.texture(binding.texture)?;
        let image = cache.0.get(texture.image.index())?.as_ref()?;
        let channel = primitive.texcoord(binding.uv_set)?;
        let (jacobian, translation) = binding.transform.to_affine2d();
        let sampler = texture.sampler.and_then(|id| scene.sampler(id));
        Some(Self {
            channel,
            jacobian,
            translation,
            flip_v: scene.space.uv_origin == Some(UvOrigin::BottomLeft),
            sampling: Sampling {
                image,
                modes: sampler.map_or([TextureAddressMode::Repeat; 2], |s| {
                    [s.address_u, s.address_v]
                }),
                nearest: sampler.is_some_and(|s| s.magnification == TexelFilter::Nearest),
                interpretation: binding.color_interpretation,
                swizzle: binding.swizzle,
                strength: binding.strength,
            },
        })
    }

    pub fn triangle(self, triangle: Triangle) -> Option<TriangleTexture<'a>> {
        let uv = triangle.rows(self.channel.domain).map(|row| {
            let [u, v] = match &self.channel.values {
                TexcoordValues::Vec2(values) => *values.get(row)?,
                TexcoordValues::Vec3(values) => {
                    let [u, v, _] = *values.get(row)?;
                    [u, v]
                }
                _ => return None,
            }
            .map(f64::from);
            let [[a, b], [c, d]] = self.jacobian;
            let [tx, ty] = self.translation;
            let [u, v] = [a * u + b * v + tx, c * u + d * v + ty];
            (u.is_finite() && v.is_finite()).then_some([u, if self.flip_v { 1.0 - v } else { v }])
        });
        Some(TriangleTexture {
            uv: [uv[0]?, uv[1]?, uv[2]?],
            sampling: self.sampling,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct TriangleTexture<'a> {
    uv: [[f64; 2]; 3],
    sampling: Sampling<'a>,
}

impl TriangleTexture<'_> {
    pub fn sample(self, w: [f64; 3]) -> [f32; 4] {
        self.sampling.sample(interpolate(self.uv, w))
    }
}

#[derive(Clone, Copy)]
struct Sampling<'a> {
    image: &'a ProjectedViewImage,
    modes: [TextureAddressMode; 2],
    nearest: bool,
    interpretation: ColorInterpretation,
    swizzle: TextureChannelSwizzle,
    strength: f32,
}

impl Sampling<'_> {
    fn sample(self, uv: [f64; 2]) -> [f32; 4] {
        let dims = dimensions(self.image);
        let pos =
            std::array::from_fn(|axis| texel_position(uv[axis], dims[axis], self.modes[axis]));
        let texel = |[x, y]: [i64; 2]| {
            let x = address(x, dims[0], self.modes[0]);
            let y = address(y, dims[1], self.modes[1]);
            let Some((x, y)) = x.zip(y) else {
                return [0.0; 4];
            };
            let rgba = rgba(self.image, y * dims[0] + x);
            let mut lanes = [1.0; 4];
            for (lane, channel) in lanes.iter_mut().zip(self.swizzle.as_slice()) {
                let value = match channel {
                    TextureChannel::Red => rgba[0],
                    TextureChannel::Green => rgba[1],
                    TextureChannel::Blue => rgba[2],
                    TextureChannel::Alpha => rgba[3],
                    TextureChannel::Zero => 0,
                    TextureChannel::One => 255,
                };
                *lane = f32::from(value) / 255.0;
            }
            let mut linear = linear_rgba(lanes, self.interpretation);
            for lane in &mut linear[..3] {
                *lane *= self.strength;
            }
            linear
        };
        if uv
            .into_iter()
            .zip(self.modes)
            .any(|(value, mode)| mode == TextureAddressMode::Decal && !(0.0..=1.0).contains(&value))
        {
            return [1.0; 4];
        }
        if self.nearest {
            return texel(pos.map(|value| value.floor() as i64));
        }
        let mut sum = [0.0; 4];
        for (tap, weight) in bilinear_taps(pos) {
            let pixel = texel(tap);
            for (lane, value) in sum.iter_mut().zip(pixel) {
                *lane += value * weight as f32;
            }
        }
        sum
    }
}

pub(super) fn dimensions(image: &ProjectedViewImage) -> [usize; 2] {
    [image.width() as usize, image.height() as usize]
}

pub(super) fn rgba(image: &ProjectedViewImage, pixel: usize) -> [u8; 4] {
    image.pixels()[pixel * 4..pixel * 4 + 4]
        .try_into()
        .expect("validated RGBA8 image")
}

pub(super) fn linear_rgba(mut rgba: [f32; 4], interpretation: ColorInterpretation) -> [f32; 4] {
    if interpretation == ColorInterpretation::SrgbColor {
        for lane in &mut rgba[..3] {
            *lane = ColorInterpretation::srgb_to_linear_channel(*lane);
        }
    }
    rgba
}

pub(super) fn bilinear_taps([x, y]: [f64; 2]) -> [([i64; 2], f64); 4] {
    let [x, y] = [x - 0.5, y - 0.5];
    let [left, top] = [x.floor(), y.floor()];
    let [u, v] = [x - left, y - top];
    let [left, top] = [left as i64, top as i64];
    [
        ([left, top], (1.0 - u) * (1.0 - v)),
        ([left + 1, top], u * (1.0 - v)),
        ([left, top + 1], (1.0 - u) * v),
        ([left + 1, top + 1], u * v),
    ]
}

fn texel_position(uv: f64, size: usize, mode: TextureAddressMode) -> f64 {
    let size = size as f64;
    let uv = match mode {
        TextureAddressMode::Repeat => uv.rem_euclid(1.0),
        TextureAddressMode::MirroredRepeat => 1.0 - (uv.rem_euclid(2.0) - 1.0).abs(),
        TextureAddressMode::ClampToBorder => return (uv * size).clamp(-1.0, size + 1.0),
        _ => uv.clamp(0.0, 1.0),
    };
    uv * size
}

fn address(index: i64, size: usize, mode: TextureAddressMode) -> Option<usize> {
    let size = size as i64;
    let index = match mode {
        TextureAddressMode::Repeat => index.rem_euclid(size),
        TextureAddressMode::ClampToBorder if !(0..size).contains(&index) => return None,
        _ => index.clamp(0, size - 1),
    };
    Some(index as usize)
}
