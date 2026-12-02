//! Encodes 2D textures as KTX2 UASTC LDR 4×4 blocks.
//!
//! The base image is resampled to block-aligned dimensions when needed. Optional
//! mips halve each axis down to 1×1, replicating edge texels for partial blocks.
//! The DFD pairs BT.709 primaries with sRGB transfer for sRGB color, or unspecified
//! primaries with linear transfer otherwise. Zstd frames are independent per level.

use std::borrow::Cow;

use baozi_core::SharedBytes;
use baozi_postprocess::{
    ImageTextureUsage, ImageTranscodeRequest, PostProcessError, TranscodedImage,
};

use crate::{DecodeLimits, Dimensions, Ktx2Supercompression, Rgba, resize};

mod container;
mod uastc;
mod zstd;

#[cfg(test)]
mod tests;

pub(crate) const BLOCK_SIDE: u32 = 4;
const BLOCK_BYTES: usize = 16;

pub(crate) struct Encoding {
    pub(crate) resized_base: Option<Dimensions>,
    pub(crate) mipmaps: bool,
    pub(crate) supercompression: Ktx2Supercompression,
}

pub(crate) fn encode(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    rgba: Rgba<'_>,
    encoding: Encoding,
) -> Result<TranscodedImage, PostProcessError> {
    request.check_cancelled()?;
    let source = limits.dimensions(rgba.dimensions.width, rgba.dimensions.height)?;
    if rgba.bytes.len() != source.rgba_bytes() {
        return Err(PostProcessError::invalid("invalid KTX2 source RGBA length"));
    }
    let base = if let Some(base) = encoding.resized_base {
        base
    } else {
        limits.dimensions(block_aligned(source.width)?, block_aligned(source.height)?)?
    };
    let srgb = request.usage == ImageTextureUsage::SrgbColor;
    let supercompressed = matches!(encoding.supercompression, Ktx2Supercompression::Zstd { .. });
    let mut layout = container::Layout::new(base, limits, encoding.mipmaps, supercompressed)?;
    let output_limit = request.max_output_bytes.min(isize::MAX as usize);
    let (mut output, has_alpha) = if supercompressed {
        encode_compressed(request, limits, rgba, &mut layout, output_limit)?
    } else {
        let mut output = allocate_output(request, layout.place_levels(output_limit)?)?;
        let has_alpha = encode_levels(
            request,
            limits,
            rgba,
            layout.levels_mut(),
            |level, pixels| encode_level(request, level.size, pixels, level.data_mut(&mut output)),
        )?;
        (output, has_alpha)
    };
    layout.write_header(&mut output, srgb, has_alpha);
    request.check_cancelled()?;
    let image = TranscodedImage::new(SharedBytes::from(output), "image/ktx2");
    request.check_cancelled()?;
    Ok(image)
}

fn encode_compressed(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    rgba: Rgba<'_>,
    layout: &mut container::Layout,
    output_limit: usize,
) -> Result<(Vec<u8>, bool), PostProcessError> {
    // Reserve the container prefix first, then let each frame spend only the remaining budget.
    let mut remaining = output_limit
        .checked_sub(layout.data_start())
        .ok_or_else(|| container::budget_error(output_limit))?;
    let mut encoded = Vec::new();
    encoded.try_reserve_exact(layout.levels().len())?;
    let has_alpha = encode_levels(
        request,
        limits,
        rgba,
        layout.levels_mut(),
        |level, pixels| {
            let (compressed, has_alpha) =
                zstd::encode_level(request, level.size, pixels, level.raw_length, remaining)?;
            level.length = compressed.len();
            remaining -= level.length;
            encoded.push(compressed);
            Ok(has_alpha)
        },
    )?;
    let length = layout.place_levels(output_limit)?;
    let mut output = Vec::new();
    output.try_reserve_exact(length)?;
    output.resize(layout.data_start(), 0);
    for mip in encoded.into_iter().rev() {
        for chunk in mip.chunks(64 * 1024) {
            request.check_cancelled()?;
            output.extend_from_slice(chunk);
        }
    }
    Ok((output, has_alpha))
}

fn encode_levels(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    mut rgba: Rgba<'_>,
    levels: &mut [container::Level],
    mut encode: impl FnMut(&mut container::Level, &[u8]) -> Result<bool, PostProcessError>,
) -> Result<bool, PostProcessError> {
    if let [base] = levels
        && base.size == rgba.dimensions
    {
        return encode(base, &rgba.bytes);
    }
    let filter = resize::Filter::for_request(request)?;
    let mut has_alpha = false;
    // Borrowed raw pixels remain owned by the scene after we replace this view.
    let borrowed_bytes = match &rgba.bytes {
        Cow::Borrowed(bytes) => bytes.len(),
        Cow::Owned(_) => 0,
    };
    for level in levels {
        if level.size != rgba.dimensions {
            // Account for the outgoing and incoming pixel planes while both are live.
            let input_bytes = match &rgba.bytes {
                Cow::Borrowed(_) => borrowed_bytes,
                Cow::Owned(bytes) => borrowed_bytes
                    .checked_add(bytes.len())
                    .ok_or_else(|| limits.pixel_limit())?,
            };
            resize::check_planes(limits, input_bytes, level.size)?;
            let bytes = filter.resize(rgba.dimensions, &rgba.bytes, level.size, || {
                request.check_cancelled()
            })?;
            rgba = Rgba {
                dimensions: level.size,
                bytes: Cow::Owned(bytes),
            };
        }
        has_alpha |= encode(level, &rgba.bytes)?;
    }
    Ok(has_alpha)
}

fn block_aligned(size: u32) -> Result<u32, PostProcessError> {
    size.checked_next_multiple_of(BLOCK_SIDE)
        .ok_or_else(|| PostProcessError::invalid("KTX2 block-aligned dimensions overflow"))
}

fn allocate_output(
    request: ImageTranscodeRequest<'_>,
    byte_len: usize,
) -> Result<Vec<u8>, PostProcessError> {
    const CHUNK_BYTES: usize = 64 * 1024;
    request.check_cancelled()?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(byte_len)?;
    while bytes.len() < byte_len {
        request.check_cancelled()?;
        let chunk = (byte_len - bytes.len()).min(CHUNK_BYTES);
        bytes.resize(bytes.len() + chunk, 0);
    }
    Ok(bytes)
}

pub(super) fn encode_block(
    size: Dimensions,
    rgba: &[u8],
    index: usize,
    has_alpha: &mut bool,
) -> [u8; BLOCK_BYTES] {
    let width = size.width as usize;
    let height = size.height as usize;
    let block_side = BLOCK_SIDE as usize;
    let blocks_wide = size.width.div_ceil(BLOCK_SIDE) as usize;
    let block_x = (index % blocks_wide) * block_side;
    let block_y = (index / blocks_wide) * block_side;
    let mut pixels = [[0; 4]; 16];

    for (row, block_row) in pixels.chunks_exact_mut(block_side).enumerate() {
        let row_start = (block_y + row).min(height - 1) * width;
        for (column, pixel) in block_row.iter_mut().enumerate() {
            let x_coord = (block_x + column).min(width - 1);
            pixel.copy_from_slice(&rgba[(row_start + x_coord) * 4..][..4]);
            *has_alpha |= pixel[3] != 255;
        }
    }

    uastc::encode(&pixels)
}

fn encode_level(
    request: ImageTranscodeRequest<'_>,
    size: Dimensions,
    rgba: &[u8],
    output: &mut [u8],
) -> Result<bool, PostProcessError> {
    let mut has_alpha = false;

    for (index, destination) in output
        .as_chunks_mut::<BLOCK_BYTES>()
        .0
        .iter_mut()
        .enumerate()
    {
        request.check_cancelled()?;
        destination.copy_from_slice(&encode_block(size, rgba, index, &mut has_alpha));
    }
    Ok(has_alpha)
}
