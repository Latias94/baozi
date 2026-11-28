use std::io::{self, Write};
use std::sync::Arc;

use baozi_postprocess::{ImageTranscodeRequest, PostProcessError, TranscodedImage};

use crate::Rgba;

pub(crate) fn encode(
    request: ImageTranscodeRequest<'_>,
    rgba: Rgba<'_>,
) -> Result<TranscodedImage, PostProcessError> {
    let limit = request.max_output_bytes;
    let mut output = BoundedPng {
        bytes: Vec::new(),
        limit,
    };
    let result = stream_png(request, &mut output, rgba);
    request.check_cancelled()?;
    result?;
    Ok(TranscodedImage::new(Arc::from(output.bytes), "image/png"))
}

fn stream_png(
    request: ImageTranscodeRequest<'_>,
    output: &mut BoundedPng,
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

struct BoundedPng {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for BoundedPng {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        let len = self
            .bytes
            .len()
            .checked_add(chunk.len())
            .filter(|&len| len <= self.limit)
            .ok_or_else(|| {
                io::Error::other(format!(
                    "PNG exceeds the remaining output budget of {} bytes",
                    self.limit
                ))
            })?;
        if len > self.bytes.capacity() {
            let capacity = len.max(self.bytes.capacity().saturating_mul(2).min(self.limit));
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
