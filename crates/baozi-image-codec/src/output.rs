use baozi_core::SharedBytes;
use std::borrow::Cow;
use std::io::{self, Write};

use baozi_postprocess::{ImageTranscodeRequest, PostProcessError, TranscodedImage};
use image_webp::{ColorType, WebPEncoder};

use crate::{DecodeLimits, Rgba};

pub(crate) fn png(
    request: ImageTranscodeRequest<'_>,
    rgba: Rgba<'_>,
) -> Result<TranscodedImage, PostProcessError> {
    let mut output = BoundedOutput::new(request, "PNG");
    let result = stream_png(request, &mut output, rgba);
    request.check_cancelled()?;
    result?;
    Ok(TranscodedImage::new(output.into_bytes(), "image/png"))
}

pub(crate) fn webp(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    rgba: Rgba<'_>,
) -> Result<TranscodedImage, PostProcessError> {
    let mut output = BoundedOutput::new(request, "WebP");
    if request.max_output_bytes < 26 {
        return Err(PostProcessError::invalid(output.limit_error().to_string()));
    }
    let dimensions = rgba.dimensions;
    if dimensions.width.max(dimensions.height) > 16_384 {
        return Err(PostProcessError::invalid(
            "WebP dimensions must not exceed 16384 pixels per axis",
        ));
    }
    let row_bytes = dimensions.width as usize * 4;
    let mut opaque = true;
    for row in rgba.bytes.chunks_exact(row_bytes) {
        request.check_cancelled()?;
        if row.iter().skip(3).step_by(4).any(|&alpha| alpha != 255) {
            opaque = false;
            break;
        }
    }
    limits.pixel_bytes(dimensions, if opaque { 11 } else { 8 })?;
    let (pixels, color) = if opaque {
        (Cow::Owned(opaque_rgb(request, rgba)?), ColorType::Rgb8)
    } else {
        (rgba.bytes, ColorType::Rgba8)
    };
    request.check_cancelled()?;
    let result = WebPEncoder::new(&mut output).encode(
        pixels.as_ref(),
        dimensions.width,
        dimensions.height,
        color,
    );
    drop(pixels);
    request.check_cancelled()?;
    result.map_err(|error| PostProcessError::invalid(format!("cannot encode WebP: {error}")))?;
    Ok(TranscodedImage::new(output.into_bytes(), "image/webp"))
}

fn opaque_rgb(
    request: ImageTranscodeRequest<'_>,
    rgba: Rgba<'_>,
) -> Result<Vec<u8>, PostProcessError> {
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(rgba.dimensions.pixels * 3)?;
    for row in rgba.bytes.chunks_exact(rgba.dimensions.width as usize * 4) {
        request.check_cancelled()?;
        for texel in row.as_chunks::<4>().0 {
            rgb.extend_from_slice(&texel[..3]);
        }
    }
    Ok(rgb)
}

fn stream_png(
    request: ImageTranscodeRequest<'_>,
    output: &mut BoundedOutput<'_>,
    rgba: Rgba<'_>,
) -> Result<(), PostProcessError> {
    let mut encoder = png::Encoder::new(output, rgba.dimensions.width, rgba.dimensions.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut png = encoder.write_header().map_err(encode_error)?;
    let mut stream = png.stream_writer().map_err(encode_error)?;
    let row_bytes = rgba.dimensions.rgba_bytes() / rgba.dimensions.height as usize;
    for row in rgba.bytes.chunks_exact(row_bytes) {
        request.check_cancelled()?;
        stream.write_all(row).map_err(encode_error)?;
    }
    stream.finish().map_err(encode_error)?;
    png.finish().map_err(encode_error)
}

fn encode_error(error: impl std::fmt::Display) -> PostProcessError {
    PostProcessError::invalid(format!("cannot encode PNG: {error}"))
}

struct BoundedOutput<'a> {
    bytes: Vec<u8>,
    request: ImageTranscodeRequest<'a>,
    format: &'static str,
}

impl<'a> BoundedOutput<'a> {
    fn new(request: ImageTranscodeRequest<'a>, format: &'static str) -> Self {
        Self {
            bytes: Vec::new(),
            request,
            format,
        }
    }

    fn limit_error(&self) -> io::Error {
        io::Error::other(format!(
            "{} exceeds the remaining output budget of {} bytes",
            self.format, self.request.max_output_bytes
        ))
    }

    fn into_bytes(self) -> SharedBytes {
        // The batch output budget counts encoded lengths. Release unused encoder capacity.
        self.bytes.into_boxed_slice().into()
    }
}

impl Write for BoundedOutput<'_> {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        self.request.check_cancelled().map_err(io::Error::other)?;
        let limit = self.request.max_output_bytes;
        let len = self
            .bytes
            .len()
            .checked_add(chunk.len())
            .filter(|&len| len <= limit)
            .ok_or_else(|| self.limit_error())?;
        if len > self.bytes.capacity() {
            let capacity = len.max(self.bytes.capacity().saturating_mul(2).min(limit));
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(io::Error::other)?;
        }
        self.bytes.extend_from_slice(chunk);
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
