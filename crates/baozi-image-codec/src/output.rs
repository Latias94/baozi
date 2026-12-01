use baozi_core::SharedBytes;
use std::borrow::Cow;
use std::io::{self, Write};

use baozi_postprocess::{ImageTranscodeRequest, PostProcessError, TranscodedImage};
use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
use image_webp::{ColorType, WebPEncoder};

use crate::{DecodeLimits, Rgba};

pub(crate) fn png(
    request: ImageTranscodeRequest<'_>,
    rgba: Rgba<'_>,
) -> Result<TranscodedImage, PostProcessError> {
    let mut output = BoundedOutput::new(request, "PNG", request.max_output_bytes);
    let result = stream_png(request, &mut output, rgba);
    request.check_cancelled()?;
    if let Err(error) = result {
        return Err(output.take_error().unwrap_or(error));
    }
    Ok(TranscodedImage::new(output.into_bytes(), "image/png"))
}

pub(crate) fn webp(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    rgba: Rgba<'_>,
) -> Result<TranscodedImage, PostProcessError> {
    let mut output = BoundedOutput::new(request, "WebP", request.max_output_bytes);
    if request.max_output_bytes < 26 {
        return Err(PostProcessError::invalid(output.limit_message()));
    }
    let dimensions = rgba.dimensions;
    if dimensions.width.max(dimensions.height) > 16_384 {
        return Err(PostProcessError::invalid(
            "WebP dimensions must not exceed 16384 pixels per axis",
        ));
    }
    let opaque = rgba.is_opaque(request)?;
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
    if let Err(error) = result {
        return Err(output
            .take_error()
            .unwrap_or_else(|| PostProcessError::invalid(format!("cannot encode WebP: {error}"))));
    }
    Ok(TranscodedImage::new(output.into_bytes(), "image/webp"))
}

pub(crate) fn jpeg(
    request: ImageTranscodeRequest<'_>,
    limits: DecodeLimits,
    rgba: Rgba<'_>,
    quality: u8,
) -> Result<TranscodedImage, PostProcessError> {
    let dimensions = rgba.dimensions;
    if dimensions.longest() > u32::from(u16::MAX) {
        return Err(PostProcessError::invalid(
            "JPEG dimensions must not exceed 65535 pixels per axis",
        ));
    }
    limits.pixel_bytes(dimensions, 7)?;
    let rgb = opaque_rgb(request, rgba)?;
    let mut output = BoundedOutput::new(request, "JPEG", request.max_output_bytes);
    let result = JpegEncoder::new_with_quality(&mut output, quality).encode(
        &rgb,
        dimensions.width,
        dimensions.height,
        ExtendedColorType::Rgb8,
    );
    request.check_cancelled()?;
    if let Err(error) = result {
        return Err(output
            .take_error()
            .unwrap_or_else(|| PostProcessError::invalid(format!("cannot encode JPEG: {error}"))));
    }
    Ok(TranscodedImage::new(output.into_bytes(), "image/jpeg"))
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
    let opaque = rgba.is_opaque(request)?;
    let mut encoder = png::Encoder::new(output, rgba.dimensions.width, rgba.dimensions.height);
    encoder.set_color(if opaque {
        png::ColorType::Rgb
    } else {
        png::ColorType::Rgba
    });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut png = encoder.write_header().map_err(encode_error)?;
    let mut stream = png.stream_writer().map_err(encode_error)?;
    let row_bytes = rgba.dimensions.rgba_bytes() / rgba.dimensions.height as usize;
    if opaque {
        let mut rgb = Vec::new();
        rgb.try_reserve_exact((row_bytes / 4) * 3)?;
        for row in rgba.bytes.chunks_exact(row_bytes) {
            request.check_cancelled()?;
            rgb.clear();
            for pixel in row.as_chunks::<4>().0 {
                rgb.extend_from_slice(&pixel[..3]);
            }
            stream.write_all(&rgb).map_err(encode_error)?;
        }
    } else {
        for row in rgba.bytes.chunks_exact(row_bytes) {
            request.check_cancelled()?;
            stream.write_all(row).map_err(encode_error)?;
        }
    }
    stream.finish().map_err(encode_error)?;
    png.finish().map_err(encode_error)
}

fn encode_error(error: impl std::fmt::Display) -> PostProcessError {
    PostProcessError::invalid(format!("cannot encode PNG: {error}"))
}

pub(crate) struct BoundedOutput<'a> {
    bytes: Vec<u8>,
    request: ImageTranscodeRequest<'a>,
    format: &'static str,
    limit: usize,
    error: Option<PostProcessError>,
}

impl<'a> BoundedOutput<'a> {
    pub(crate) fn new(
        request: ImageTranscodeRequest<'a>,
        format: &'static str,
        limit: usize,
    ) -> Self {
        Self {
            bytes: Vec::new(),
            request,
            format,
            limit,
            error: None,
        }
    }

    fn limit_message(&self) -> String {
        format!(
            "{} exceeds the remaining output budget of {} bytes",
            self.format, self.limit
        )
    }

    fn record_error(&mut self, error: PostProcessError) -> io::Error {
        let message = error.to_string();
        if self.error.is_none() {
            self.error = Some(error);
        }
        io::Error::other(message)
    }

    pub(crate) fn take_error(&mut self) -> Option<PostProcessError> {
        self.error.take()
    }

    fn into_bytes(self) -> SharedBytes {
        // The batch output budget counts encoded lengths. Release unused encoder capacity.
        self.bytes.into_boxed_slice().into()
    }

    pub(crate) fn into_box(self) -> Box<[u8]> {
        self.bytes.into_boxed_slice()
    }
}

impl Write for BoundedOutput<'_> {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        if let Err(error) = self.request.check_cancelled() {
            return Err(self.record_error(error));
        }
        let limit = self.limit;
        let Some(len) = self
            .bytes
            .len()
            .checked_add(chunk.len())
            .filter(|&len| len <= limit)
        else {
            let message = self.limit_message();
            return Err(self.record_error(PostProcessError::invalid(message)));
        };
        if len > self.bytes.capacity() {
            let capacity = len.max(self.bytes.capacity().saturating_mul(2).min(limit));
            if let Err(error) = self.bytes.try_reserve_exact(capacity - self.bytes.len()) {
                return Err(self.record_error(PostProcessError::from(error)));
            }
        }
        self.bytes.extend_from_slice(chunk);
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
