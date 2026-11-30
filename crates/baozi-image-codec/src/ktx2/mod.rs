use baozi_core::SharedBytes;
use baozi_postprocess::{ImageTranscodeRequest, PostProcessError, TranscodedImage};

use crate::{DecodeLimits, Dimensions, Rgba};

mod container;
mod mipmaps;
mod uastc;

#[cfg(test)]
mod tests;

const BLOCK_SIDE: u32 = 4;
const BLOCK_BYTES: usize = 16;

pub(crate) fn encode(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    rgba: Rgba<'_>,
    srgb: bool,
    normal_map: bool,
    mipmaps: bool,
) -> Result<TranscodedImage, PostProcessError> {
    request.check_cancelled()?;
    let source = limits.dimensions(rgba.dimensions.width, rgba.dimensions.height)?;
    if rgba.bytes.len() != source.rgba_bytes() {
        return Err(PostProcessError::invalid("invalid KTX2 source RGBA length"));
    }
    let base = limits.dimensions(block_aligned(source.width)?, block_aligned(source.height)?)?;
    let resize_base = base.width != source.width || base.height != source.height;
    let layout = container::Layout::new(base, limits, mipmaps, request.max_output_bytes)?;
    check_pixel_working_set(limits, source, resize_base, layout.levels())?;

    let mut output = allocate_output(request, layout.byte_len())?;
    let srgb = srgb && !normal_map;
    let filter = mipmaps::Filter::new(srgb, normal_map);
    let mut size = source;
    let mut work: Option<Vec<u8>> = None;
    let mut has_alpha = false;

    for (index, level) in layout.levels().iter().enumerate() {
        if index != 0 || resize_base {
            work = Some(filter.resize(
                size,
                work.as_deref().unwrap_or(rgba.bytes.as_ref()),
                level.size,
                || request.check_cancelled(),
            )?);
        }
        size = level.size;
        has_alpha |= encode_level(
            request,
            size,
            work.as_deref().unwrap_or(rgba.bytes.as_ref()),
            level.data_mut(&mut output),
        )?;
    }

    drop(work);
    drop(rgba);
    layout.write_header(&mut output, srgb, has_alpha);
    request.check_cancelled()?;
    let image = TranscodedImage::new(SharedBytes::from(output), "image/ktx2");
    request.check_cancelled()?;
    Ok(image)
}

fn block_aligned(size: u32) -> Result<u32, PostProcessError> {
    size.checked_next_multiple_of(BLOCK_SIDE)
        .ok_or_else(|| PostProcessError::invalid("KTX2 block-aligned dimensions overflow"))
}

fn check_pixel_working_set(
    limits: DecodeLimits,
    source: Dimensions,
    resize_base: bool,
    levels: &[container::Level],
) -> Result<(), PostProcessError> {
    let source_bytes = source.rgba_bytes();
    let mut previous_work_bytes = 0usize;
    for level in levels.iter().skip(usize::from(!resize_base)) {
        let next_work_bytes = level.size.rgba_bytes();
        let total = source_bytes
            .checked_add(previous_work_bytes)
            .and_then(|sum| sum.checked_add(next_work_bytes))
            .ok_or_else(|| limits.pixel_limit())?;
        limits.check_pixel_bytes(total)?;
        previous_work_bytes = next_work_bytes;
    }
    Ok(())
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

fn encode_level(
    request: ImageTranscodeRequest<'_>,
    size: Dimensions,
    rgba: &[u8],
    output: &mut [u8],
) -> Result<bool, PostProcessError> {
    let width = size.width as usize;
    let height = size.height as usize;
    let block_side = BLOCK_SIDE as usize;
    let blocks_wide = size.width.div_ceil(BLOCK_SIDE) as usize;
    let mut has_alpha = false;

    for (index, destination) in output
        .as_chunks_mut::<BLOCK_BYTES>()
        .0
        .iter_mut()
        .enumerate()
    {
        request.check_cancelled()?;
        let block_x = (index % blocks_wide) * block_side;
        let block_y = (index / blocks_wide) * block_side;
        let mut pixels = [[0; 4]; 16];

        for (row, block_row) in pixels.chunks_exact_mut(block_side).enumerate() {
            let row_start = (block_y + row).min(height - 1) * width;
            for (column, pixel) in block_row.iter_mut().enumerate() {
                let x_coord = (block_x + column).min(width - 1);
                pixel.copy_from_slice(&rgba[(row_start + x_coord) * 4..][..4]);
                has_alpha |= pixel[3] != 255;
            }
        }

        destination.copy_from_slice(&uastc::encode(&pixels));
    }
    Ok(has_alpha)
}
