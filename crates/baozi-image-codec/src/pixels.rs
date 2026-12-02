//! Normalizes pixel layouts to tightly packed, straight-alpha RGBA8.
//!
//! Layout conversion preserves the source transfer curve. The resize filter handles sRGB
//! lookup and re-encoding, opacity-weighted color, and normal-vector renormalization.

use std::borrow::Cow;

use baozi_core::PixelFormat;
use baozi_postprocess::PostProcessError;
use image::ColorType;

use crate::decode::DecodeContext;
use crate::{DecodeLimits, Dimensions, Rgba};

pub(crate) fn validate_raw(
    dimensions: Dimensions,
    format: PixelFormat,
    bytes: &[u8],
) -> Result<(), PostProcessError> {
    let bpp = format.bytes_per_pixel();
    if dimensions.pixels.checked_mul(bpp) != Some(bytes.len()) {
        return Err(PostProcessError::invalid(
            "raw image pixel byte count does not match its layout",
        ));
    }
    Ok(())
}

pub(crate) fn raw<'a>(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    dimensions: Dimensions,
    format: PixelFormat,
    bytes: &'a [u8],
) -> Result<Rgba<'a>, PostProcessError> {
    validate_raw(dimensions, format, bytes)?;
    let bpp = format.bytes_per_pixel();
    let bytes = if format == PixelFormat::Rgba8 {
        Cow::Borrowed(bytes)
    } else {
        // The borrowed input stays live while a separate RGBA8 plane is written.
        limits.pixel_bytes(dimensions, bpp + 4)?;
        let pixels = convert(request, dimensions, bytes, bpp, |source| {
            let mut rgba = [0, 0, 0, 255];
            if format == PixelFormat::Bgra8 {
                rgba.copy_from_slice(source);
                rgba.swap(0, 2);
            } else {
                let channels = format.channels();
                let component_bytes = bpp / channels;
                for (output, component) in rgba.iter_mut().zip(source.chunks_exact(component_bytes))
                {
                    *output = match *component {
                        [value] => value,
                        [lo, hi] => unorm16(u16::from_le_bytes([lo, hi])),
                        [a, b, c, d] if format.is_float() => {
                            let value = f32::from_le_bytes([a, b, c, d]);
                            if !(0.0..=1.0).contains(&value) {
                                return Err(PostProcessError::invalid(
                                    "raw floating-point image samples must be finite in [0, 1]",
                                ));
                            }
                            (value * 255.0).round() as u8
                        }
                        _ => {
                            return Err(PostProcessError::invalid(
                                "unsupported raw pixel component",
                            ));
                        }
                    };
                }
            }
            Ok(rgba)
        })?;
        Cow::Owned(pixels)
    };
    Ok(Rgba { dimensions, bytes })
}

pub(crate) fn raster(
    request: DecodeContext<'_>,
    dimensions: Dimensions,
    mut bytes: Vec<u8>,
    color: ColorType,
    alpha_only: bool,
    big_endian: bool,
) -> Result<Rgba<'static>, PostProcessError> {
    if color == ColorType::Rgba8 {
        return Ok(Rgba {
            dimensions,
            bytes: Cow::Owned(bytes),
        });
    }
    if color == ColorType::Rgb8 {
        let size = dimensions.rgba_bytes();
        bytes.try_reserve_exact(size - bytes.len())?;
        bytes.resize(size, 0);
        let row_texels = dimensions.width as usize;
        // Expand from the end so each four-byte write leaves unread RGB samples intact.
        for start in (0..dimensions.pixels).step_by(row_texels).rev() {
            request.check_cancelled()?;
            for index in (start..start + row_texels).rev() {
                let source = index * 3;
                let [red, green, blue] = bytes[source..][..3] else {
                    unreachable!();
                };
                let target = index * 4;
                bytes[target..][..4].copy_from_slice(&[red, green, blue, 255]);
            }
        }
        return Ok(Rgba {
            dimensions,
            bytes: Cow::Owned(bytes),
        });
    }
    let bpp = usize::from(color.bytes_per_pixel());
    let sample = |pair| {
        unorm16(if big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_ne_bytes(pair)
        })
    };
    let rgba = convert(request, dimensions, &bytes, bpp, |pixel| {
        let rgba = match (color, pixel) {
            // Alpha-only decoders also report L8. Interpret those bytes as coverage.
            (ColorType::L8, &[a]) if alpha_only => [0, 0, 0, a],
            (ColorType::L8, &[l]) => [l, l, l, 255],
            (ColorType::La8, &[l, a]) => [l, l, l, a],
            (ColorType::L16, &[l0, l1]) => {
                let l = sample([l0, l1]);
                [l, l, l, 255]
            }
            (ColorType::La16, &[l0, l1, a0, a1]) => {
                let l = sample([l0, l1]);
                [l, l, l, sample([a0, a1])]
            }
            (ColorType::Rgb16, &[r0, r1, g0, g1, b0, b1]) => {
                [sample([r0, r1]), sample([g0, g1]), sample([b0, b1]), 255]
            }
            (ColorType::Rgba16, &[r0, r1, g0, g1, b0, b1, a0, a1]) => [
                sample([r0, r1]),
                sample([g0, g1]),
                sample([b0, b1]),
                sample([a0, a1]),
            ],
            _ => {
                return Err(PostProcessError::invalid(
                    "unsupported decoded image channel layout",
                ));
            }
        };
        Ok(rgba)
    })?;
    Ok(Rgba {
        dimensions,
        bytes: Cow::Owned(rgba),
    })
}

fn convert(
    request: DecodeContext<'_>,
    dimensions: Dimensions,
    bytes: &[u8],
    bpp: usize,
    pixel: impl Fn(&[u8]) -> Result<[u8; 4], PostProcessError>,
) -> Result<Vec<u8>, PostProcessError> {
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(dimensions.rgba_bytes())?;
    for row in bytes.chunks_exact(dimensions.width as usize * bpp) {
        request.check_cancelled()?;
        for source in row.chunks_exact(bpp) {
            rgba.extend_from_slice(&pixel(source)?);
        }
    }
    Ok(rgba)
}

fn unorm16(value: u16) -> u8 {
    // Round to the nearest 8-bit UNORM value, keeping both endpoints exact.
    ((u32::from(value) + 128) / 257) as u8
}
