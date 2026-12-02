use std::borrow::Cow;

use baozi_core::{TextureChannel, TextureChannelSwizzle};
use baozi_postprocess::{ImageTextureUsage, ImageTranscodeRequest, PostProcessError};

use crate::{DecodeLimits, Dimensions, Rgba};

pub(crate) fn rescale<'a>(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    source: Rgba<'a>,
    target: Dimensions,
) -> Result<Rgba<'a>, PostProcessError> {
    check_planes(limits, source.dimensions.rgba_bytes(), target)?;
    let filter = Filter::for_request(request)?;
    let bytes = filter.resize(source.dimensions, &source.bytes, target, || {
        request.check_cancelled()
    })?;
    drop(source);
    Ok(Rgba {
        dimensions: target,
        bytes: Cow::Owned(bytes),
    })
}

pub(crate) fn check_planes(
    limits: DecodeLimits,
    input_bytes: usize,
    target: Dimensions,
) -> Result<(), PostProcessError> {
    let bytes = input_bytes
        .checked_add(target.rgba_bytes())
        .ok_or_else(|| limits.pixel_limit())?;
    limits.check_pixel_bytes(bytes)
}

#[derive(Clone, Copy)]
pub(crate) enum NormalMap {
    Rgb,
    Rg,
}

impl NormalMap {
    fn decode(self, [red, green, blue]: [u8; 3]) -> [f64; 3] {
        let signed = |value| f64::from(value) * 2.0 - 255.0;
        let x = signed(red);
        let y = signed(green);
        match self {
            Self::Rgb => [x, y, signed(blue)],
            Self::Rg => {
                const RADIUS: f64 = 255.0;
                let length_squared = x * x + y * y;
                if length_squared > RADIUS * RADIUS {
                    let project = RADIUS / length_squared.sqrt();
                    [x * project, y * project, 0.0]
                } else {
                    [x, y, (RADIUS * RADIUS - length_squared).sqrt()]
                }
            }
        }
    }
}

pub(crate) struct Filter {
    srgb: Option<[f64; 256]>,
    normal_map: Option<NormalMap>,
    premultiply_alpha: bool,
}

impl Filter {
    pub(crate) fn new(srgb: bool, normal_map: Option<NormalMap>, premultiply_alpha: bool) -> Self {
        let srgb = (srgb && normal_map.is_none())
            .then(|| std::array::from_fn(|index| srgb_to_linear(index as f64 / 255.0)));
        Self {
            srgb,
            normal_map,
            premultiply_alpha: premultiply_alpha && normal_map.is_none(),
        }
    }

    pub(crate) fn for_request(
        request: ImageTranscodeRequest<'_>,
    ) -> Result<Self, PostProcessError> {
        let normal_map = if request.usage == ImageTextureUsage::Normal {
            Some(match request.normal_swizzle() {
                Some(TextureChannelSwizzle::RGB) => NormalMap::Rgb,
                Some(TextureChannelSwizzle::Two([TextureChannel::Red, TextureChannel::Green])) => {
                    NormalMap::Rg
                }
                Some(_) => {
                    return Err(PostProcessError::invalid(
                        "cannot filter a normal map with an unsupported channel swizzle (expected RGB or RG)",
                    ));
                }
                None => {
                    return Err(PostProcessError::invalid(
                        "cannot filter a shared normal map with conflicting channel swizzles",
                    ));
                }
            })
        } else {
            None
        };
        Ok(Self::new(
            request.usage == ImageTextureUsage::SrgbColor,
            normal_map,
            request.alpha_is_opacity(),
        ))
    }

    pub(crate) fn resize(
        &self,
        source: Dimensions,
        rgba: &[u8],
        target: Dimensions,
        mut check_cancelled: impl FnMut() -> Result<(), PostProcessError>,
    ) -> Result<Vec<u8>, PostProcessError> {
        check_cancelled()?;
        let mut output = Vec::new();
        output.try_reserve_exact(target.rgba_bytes())?;
        let source_width = source.width as usize;
        let area = f64::from(source.width) * f64::from(source.height);
        let pixels = rgba.as_chunks::<4>().0;

        let mut samples = 0usize;
        for row in 0..target.height {
            let vertical = Footprint::new(row, source.height, target.height);
            for column in 0..target.width {
                if column.is_multiple_of(256) {
                    check_cancelled()?;
                }
                let horizontal = Footprint::new(column, source.width, target.width);
                let mut sums = [0.0; 4];

                for source_row in vertical.indices() {
                    let row_start = source_row * source_width;
                    let vertical_weight = vertical.coverage(source_row);
                    for source_column in horizontal.indices() {
                        samples = samples.wrapping_add(1);
                        if samples.is_multiple_of(4096) {
                            check_cancelled()?;
                        }
                        let weight = vertical_weight * horizontal.coverage(source_column);
                        self.accumulate(&mut sums, pixels[row_start + source_column], weight);
                    }
                }
                output.extend_from_slice(&self.finish(sums, area));
            }
        }
        Ok(output)
    }

    fn accumulate(&self, sums: &mut [f64; 4], [red, green, blue, alpha]: [u8; 4], weight: f64) {
        let alpha = f64::from(alpha);
        sums[3] += alpha * weight;
        let weight = if self.premultiply_alpha {
            alpha * weight
        } else {
            weight
        };
        let rgb = [red, green, blue];
        let values = if let Some(normal_map) = self.normal_map {
            normal_map.decode(rgb)
        } else {
            rgb.map(|sample| match &self.srgb {
                Some(table) => table[sample as usize],
                None => f64::from(sample),
            })
        };
        for (sum, value) in sums[..3].iter_mut().zip(values) {
            *sum += value * weight;
        }
    }

    fn finish(&self, [red, green, blue, alpha]: [f64; 4], area: f64) -> [u8; 4] {
        let rgb = [red, green, blue];
        let color_area = if self.premultiply_alpha { alpha } else { area };
        let rgb = if self.normal_map.is_some() {
            normalize(rgb)
        } else if color_area == 0.0 {
            [0.0; 3]
        } else if self.srgb.is_some() {
            rgb.map(|sum| linear_to_srgb(sum / color_area) * 255.0)
        } else {
            rgb.map(|sum| sum / color_area)
        };
        let [red, green, blue] = rgb.map(quantize);
        [red, green, blue, quantize(alpha / area)]
    }
}

struct Footprint {
    start: u64,
    end: u64,
    stride: u64,
}

impl Footprint {
    fn new(index: u32, source_size: u32, target_size: u32) -> Self {
        let source_size = u64::from(source_size);
        let start = u64::from(index) * source_size;
        Self {
            start,
            end: start + source_size,
            stride: u64::from(target_size),
        }
    }

    fn indices(&self) -> std::ops::Range<usize> {
        (self.start / self.stride) as usize..self.end.div_ceil(self.stride) as usize
    }

    fn coverage(&self, index: usize) -> f64 {
        let start = index as u64 * self.stride;
        (self.end.min(start + self.stride) - self.start.max(start)) as f64
    }
}

fn normalize(rgb: [f64; 3]) -> [f64; 3] {
    let length = rgb
        .iter()
        .map(|component| component * component)
        .sum::<f64>()
        .sqrt();
    if length == 0.0 {
        [128.0, 128.0, 255.0]
    } else {
        rgb.map(|component| (component / length + 1.0) * 127.5)
    }
}

fn quantize(value: f64) -> u8 {
    value.round() as u8
}

fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f64) -> f64 {
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}
