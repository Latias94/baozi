use std::borrow::Cow;
use std::fmt;

use baozi_postprocess::PostProcessError;
use rusty_dds::{
    AlphaMode, Caps2, D3D10ResourceDimension, D3DFormat, DdsView, DecodeContent, DxgiFormat,
    FourCC, Header10, SubresourceId,
};

use crate::{DecodeLimits, Dimensions, Rgba, decode::DecodeContext, zeroed};

pub(crate) fn decode(
    limits: DecodeLimits,
    request: DecodeContext<'_>,
    bytes: &[u8],
    passthrough_maximum: Option<u32>,
) -> Result<Option<Rgba<'static>>, PostProcessError> {
    let mut dds = DdsView::parse(bytes).map_err(invalid)?;
    if dds.is_cubemap()
        || dds
            .header
            .caps2
            .intersects(Caps2::CUBEMAP | Caps2::CUBEMAP_ALLFACES | Caps2::VOLUME)
        || dds.header.depth.is_some_and(|depth| depth != 1)
        || dds.header10.as_ref().is_some_and(|header| {
            header.resource_dimension != D3D10ResourceDimension::Texture2D || header.array_size != 1
        })
    {
        return Err(invalid("only a single 2D texture is supported"));
    }
    let dimensions = request.dimensions(limits, dds.header.width, dds.header.height)?;
    let levels = dds.get_num_mipmap_levels();
    if levels == 0 || levels > dimensions.width.max(dimensions.height).ilog2() + 1 {
        return Err(invalid("invalid mip level count"));
    }

    let alpha = alpha_mode(&dds)?;
    normalize_legacy_bc45(&mut dds);
    if dds.get_dxgi_format() == Some(DxgiFormat::R8G8B8A8_UInt) {
        return Err(invalid("unnormalized integer formats are unsupported"));
    }
    let layout = match dds.decode_content() {
        Ok(content) => Layout::Rgba8 {
            signed_channels: match content {
                DecodeContent::Bc4SNorm => 1,
                DecodeContent::Bc5SNorm => 2,
                _ => 0,
            },
        },
        Err(_) if dds.hdr_decode_content().is_ok() => Layout::FloatRows,
        Err(error) => uncompressed_layout(&dds).ok_or_else(|| invalid(error))?,
    };
    if dds.header.pitch.is_some() && dds.header.pitch != dds.get_pitch() {
        return Err(invalid("uncompressed rows must be tightly packed"));
    }
    dds.surface(SubresourceId::mip_layer(levels - 1, 0))
        .map_err(invalid)?;
    request.check_cancelled()?;
    if passthrough_maximum.is_some_and(|maximum| dimensions.longest() <= maximum) {
        return Ok(None);
    }
    let pixels = match layout {
        Layout::Rgba8 { signed_channels } => {
            decode_rgba8(request, dimensions, &dds, alpha, signed_channels)?
        }
        Layout::FloatRows => decode_float_rows(request, limits, dimensions, &dds, alpha)?,
    };
    Ok(Some(Rgba {
        dimensions,
        bytes: Cow::Owned(pixels),
    }))
}

fn invalid(error: impl fmt::Display) -> PostProcessError {
    PostProcessError::invalid(format!("DDS: {error}"))
}

fn alpha_mode(dds: &DdsView<'_>) -> Result<AlphaMode, PostProcessError> {
    let mode = if let Some(header) = &dds.header10 {
        header.alpha_mode
    } else if matches!(
        dds.get_d3d_format(),
        Some(D3DFormat::DXT2 | D3DFormat::DXT4)
    ) {
        AlphaMode::PreMultiplied
    } else {
        AlphaMode::Unknown
    };
    if mode == AlphaMode::Custom {
        return Err(invalid("custom alpha is unsupported"));
    }
    Ok(mode)
}

fn normalize_legacy_bc45(dds: &mut DdsView<'_>) {
    if dds.header10.is_some() {
        return;
    }
    let format = match dds.header.spf.fourcc {
        Some(FourCC(FourCC::BC4_UNORM)) => DxgiFormat::BC4_UNorm,
        Some(FourCC(FourCC::BC4_SNORM)) => DxgiFormat::BC4_SNorm,
        Some(FourCC(code)) if code == u32::from_le_bytes(*b"BC5U") => DxgiFormat::BC5_UNorm,
        Some(FourCC(FourCC::BC5_SNORM)) => DxgiFormat::BC5_SNorm,
        _ => return,
    };
    dds.header10 = Some(Header10::new(
        format,
        false,
        D3D10ResourceDimension::Texture2D,
        1,
        AlphaMode::Unknown,
    ));
}

enum Layout {
    Rgba8 { signed_channels: usize },
    FloatRows,
}

// Additional uncompressed layouts outside the library's BCn/RGBA8 decode matrix.
fn uncompressed_layout(dds: &DdsView<'_>) -> Option<Layout> {
    if let Some(format) = dds.get_dxgi_format() {
        return match format {
            DxgiFormat::B8G8R8X8_UNorm
            | DxgiFormat::B8G8R8X8_Typeless
            | DxgiFormat::B8G8R8X8_UNorm_sRGB => Some(Layout::Rgba8 { signed_channels: 0 }),
            DxgiFormat::R16G16B16A16_UNorm
            | DxgiFormat::R16G16_UNorm
            | DxgiFormat::R16_UNorm
            | DxgiFormat::R8G8_UNorm
            | DxgiFormat::R8_UNorm
            | DxgiFormat::A8_UNorm
            | DxgiFormat::R10G10B10A2_UNorm
            | DxgiFormat::B5G6R5_UNorm
            | DxgiFormat::B5G5R5A1_UNorm
            | DxgiFormat::B4G4R4A4_UNorm => Some(Layout::FloatRows),
            _ => None,
        };
    }
    match dds.get_d3d_format()? {
        D3DFormat::X8R8G8B8 | D3DFormat::X8B8G8R8 => Some(Layout::Rgba8 { signed_channels: 0 }),
        D3DFormat::R8G8B8
        | D3DFormat::A16B16G16R16
        | D3DFormat::G16R16
        | D3DFormat::A2B10G10R10
        | D3DFormat::A2R10G10B10
        | D3DFormat::R5G6B5
        | D3DFormat::A1R5G5B5
        | D3DFormat::X1R5G5B5
        | D3DFormat::A4R4G4B4
        | D3DFormat::X4R4G4B4
        | D3DFormat::A8
        | D3DFormat::L8
        | D3DFormat::L16
        | D3DFormat::A8L8
        | D3DFormat::A4L4 => Some(Layout::FloatRows),
        _ => None,
    }
}

fn decode_rgba8(
    request: DecodeContext<'_>,
    dimensions: Dimensions,
    dds: &DdsView<'_>,
    alpha: AlphaMode,
    signed_channels: usize,
) -> Result<Vec<u8>, PostProcessError> {
    let base = SubresourceId::default();
    let block_rows = dds.block_rows(base).map_err(invalid)?;
    let block_height = dds.get_pitch_height().min(dimensions.height) as usize;
    let row_bytes = dimensions.rgba_bytes() / dimensions.height as usize;
    let mut pixels = zeroed(dimensions.rgba_bytes())?;
    for (row, target) in (0..block_rows).zip(pixels.chunks_mut(row_bytes * block_height)) {
        request.check_cancelled()?;
        // A one-block-row decode also keeps the upstream BC7 decoder on its serial path.
        dds.decode_block_rows_into(base, row..row + 1, target)
            .map_err(invalid)?;
        if signed_channels != 0 || matches!(alpha, AlphaMode::Opaque | AlphaMode::PreMultiplied) {
            for pixel in target.as_chunks_mut::<4>().0 {
                for channel in &mut pixel[..signed_channels] {
                    let signed = i32::from(*channel as i8).max(-127);
                    *channel = (((signed + 127) * 255 + 127) / 254) as u8;
                }
                apply_alpha(pixel, alpha);
            }
        }
    }
    Ok(pixels)
}

fn decode_float_rows(
    request: DecodeContext<'_>,
    limits: DecodeLimits,
    dimensions: Dimensions,
    dds: &DdsView<'_>,
    alpha: AlphaMode,
) -> Result<Vec<u8>, PostProcessError> {
    let base = SubresourceId::default();
    let block_rows = dds.block_rows_f32(base).map_err(invalid)?;
    let block_height = dds.get_pitch_height().min(dimensions.height) as usize;
    let row_samples = dimensions.rgba_bytes() / dimensions.height as usize * block_height;
    let scratch_bytes = row_samples
        .checked_mul(size_of::<f32>())
        .ok_or_else(|| limits.pixel_limit())?;
    if scratch_bytes > limits.max_pixel_bytes - dimensions.rgba_bytes() {
        return Err(limits.pixel_limit());
    }
    let mut samples = zeroed::<f32>(row_samples)?;
    let mut pixels = zeroed::<u8>(dimensions.rgba_bytes())?;
    for (row, target) in (0..block_rows).zip(pixels.chunks_mut(row_samples)) {
        request.check_cancelled()?;
        let samples = &mut samples[..target.len()];
        dds.decode_block_rows_f32_into(base, row..row + 1, samples)
            .map_err(invalid)?;
        for (pixel, samples) in target
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(samples.as_chunks::<4>().0)
        {
            let [red, green, blue, opacity] = *samples;
            let rgb_scale = match alpha {
                AlphaMode::PreMultiplied if opacity == 0.0 => 0.0,
                AlphaMode::PreMultiplied => 1.0 / opacity,
                _ => 1.0,
            };
            let opacity = if alpha == AlphaMode::Opaque {
                1.0
            } else {
                opacity
            };
            *pixel = [
                red * rgb_scale,
                green * rgb_scale,
                blue * rgb_scale,
                opacity,
            ]
            .map(|sample| (sample * 255.0).round() as u8);
        }
    }
    Ok(pixels)
}

fn apply_alpha([red, green, blue, alpha]: &mut [u8; 4], mode: AlphaMode) {
    match mode {
        AlphaMode::Opaque => *alpha = 255,
        AlphaMode::PreMultiplied => {
            let alpha = u32::from(*alpha);
            for channel in [red, green, blue] {
                *channel = (u32::from(*channel) * 255 + alpha / 2)
                    .checked_div(alpha)
                    .unwrap_or(0)
                    .min(255) as u8;
            }
        }
        _ => {}
    }
}
