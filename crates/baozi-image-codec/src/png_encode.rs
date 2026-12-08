//! Lossless PNG output for RGBA8 pixels and texture preparation passes.

use std::io::{self, Write};

use baozi_core::{ImageData, SharedBytes};
use baozi_postprocess::{PassContext, PostProcessError};

use crate::{
    DecodeLimits, Dimensions, ImageContainerFormat, Rgba, decode, inspect, raster, zeroed,
};

/// Encodes tightly packed, straight-alpha RGBA8 pixels as an eight-bit PNG.
///
/// # Errors
///
/// Returns an error if either dimension is zero, the pixel length differs from
/// `width * height * 4`, or the PNG encoder fails.
pub fn encode_rgba8_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, PostProcessError> {
    let len = usize::try_from(width)
        .ok()
        .zip(usize::try_from(height).ok())
        .and_then(|(width, height)| width.checked_mul(height))
        .and_then(|pixels| pixels.checked_mul(4));
    if width == 0 || height == 0 || len != Some(rgba.len()) {
        return Err(PostProcessError::invalid(
            "RGBA8 PNG requires nonzero dimensions and exactly four bytes per pixel",
        ));
    }
    let mut output = Vec::new();
    let mut png =
        write_header(&mut output, width, height, png::ColorType::Rgba).map_err(encode_error)?;
    let mut stream = png.stream_writer().map_err(encode_error)?;
    stream
        .write_all(rgba)
        .map_err(|error| encode_error(error.into()))?;
    stream.finish().map_err(encode_error)?;
    png.finish().map_err(encode_error)?;
    Ok(output)
}

pub(super) fn encode_rows(
    dimensions: Dimensions,
    color: png::ColorType,
    remaining: &mut usize,
    context: &PassContext<'_>,
    mut fill_row: impl FnMut(usize, &mut [u8]),
) -> Result<SharedBytes, PostProcessError> {
    let mut output = BoundedPng {
        bytes: Vec::new(),
        limit: *remaining,
        context,
    };
    let mut png = write_header(&mut output, dimensions.width, dimensions.height, color)
        .map_err(encode_error)?;
    let mut stream = png.stream_writer().map_err(encode_error)?;
    let mut row = zeroed(dimensions.width as usize * color.samples())?;
    for row_index in 0..dimensions.height as usize {
        context.check_cancelled()?;
        fill_row(row_index, &mut row);
        stream
            .write_all(&row)
            .map_err(|error| encode_error(error.into()))?;
    }
    stream.finish().map_err(encode_error)?;
    png.finish().map_err(encode_error)?;
    context.check_cancelled()?;
    *remaining -= output.bytes.len();
    Ok(output.bytes.into_boxed_slice().into())
}

/// Excludes KTX2 even when it still carries a raster URI from before compression.
pub(super) fn decode_source<'a>(
    source: &'a ImageData,
    limits: DecodeLimits,
    context: &PassContext<'_>,
) -> Result<Option<Rgba<'a>>, PostProcessError> {
    context.check_cancelled()?;
    if let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = source
        && inspect::encoded_format(bytes, media_type.as_deref(), uri.as_deref())
            == ImageContainerFormat::Ktx2
    {
        return Ok(None);
    }
    decode::rgba(
        source,
        limits,
        decode::DecodeContext::new(&|| context.check_cancelled()),
        raster::Passthrough::None,
    )
}

pub(super) fn write_header<W: Write>(
    output: W,
    width: u32,
    height: u32,
    color: png::ColorType,
) -> Result<png::Writer<W>, png::EncodingError> {
    let mut encoder = png::Encoder::new(output, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    // The balanced preset also selects adaptive row filtering.
    encoder.set_compression(png::Compression::Balanced);
    encoder.write_header()
}

fn encode_error(error: png::EncodingError) -> PostProcessError {
    if let png::EncodingError::IoError(error) = error {
        return error.downcast().unwrap_or_else(|error| {
            PostProcessError::invalid(format!("cannot encode PNG: {error}"))
        });
    }
    PostProcessError::invalid(format!("cannot encode PNG: {error}"))
}

struct BoundedPng<'a> {
    bytes: Vec<u8>,
    limit: usize,
    context: &'a PassContext<'a>,
}

impl Write for BoundedPng<'_> {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        self.context.check_cancelled().map_err(io::Error::other)?;
        let len = self
            .bytes
            .len()
            .checked_add(chunk.len())
            .filter(|&len| len <= self.limit)
            .ok_or_else(|| {
                io::Error::other(PostProcessError::invalid(format!(
                    "PNG exceeds the remaining output budget of {} bytes",
                    self.limit
                )))
            })?;
        if len > self.bytes.capacity() {
            let capacity = len.max(self.bytes.capacity().saturating_mul(2).min(self.limit));
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(|error| io::Error::other(PostProcessError::from(error)))?;
        }
        self.bytes.extend_from_slice(chunk);
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
