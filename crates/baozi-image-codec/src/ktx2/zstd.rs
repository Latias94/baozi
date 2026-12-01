use std::{
    cell::Cell,
    io::{self, Read, Write},
};

use baozi_postprocess::{ImageTranscodeRequest, PostProcessError};
use ruzstd::encoding::{CompressionLevel, compress};

use crate::{
    Dimensions,
    ktx2::{BLOCK_BYTES, encode_block},
    output::BoundedOutput,
};

pub(super) fn encode_level(
    request: ImageTranscodeRequest<'_>,
    size: Dimensions,
    rgba: &[u8],
    raw_length: usize,
    limit: usize,
) -> Result<(Box<[u8]>, bool), PostProcessError> {
    request.check_cancelled()?;
    let mut output = BoundedOutput::new(request, "KTX2 Zstandard mip", limit);
    let stopped = Cell::new(false);
    let mut has_alpha = false;
    let total_blocks = raw_length / BLOCK_BYTES;
    // Stream UASTC 4x4 blocks directly into ruzstd so no uncompressed mip buffer
    // is allocated while RGBA pixels remain live. Because ruzstd unwraps reads and
    // writes, a shared stop flag makes the source return EOF and the sink discard
    // writes as soon as cancellation, allocation, or budget checks fail.
    compress(
        UastcReader {
            size,
            rgba,
            next_block: 0,
            total_blocks,
            pending: [0; BLOCK_BYTES],
            pending_pos: BLOCK_BYTES,
            has_alpha: &mut has_alpha,
            request,
            stopped: &stopped,
        },
        FrameWriter {
            output: &mut output,
            stopped: &stopped,
        },
        CompressionLevel::Fastest,
    );
    request.check_cancelled()?;
    if let Some(error) = output.take_error() {
        return Err(error);
    }
    Ok((output.into_box(), has_alpha))
}

struct UastcReader<'a, 'pixels, 'state> {
    size: Dimensions,
    rgba: &'pixels [u8],
    next_block: usize,
    total_blocks: usize,
    pending: [u8; BLOCK_BYTES],
    pending_pos: usize,
    has_alpha: &'state mut bool,
    request: ImageTranscodeRequest<'a>,
    stopped: &'state Cell<bool>,
}

impl Read for UastcReader<'_, '_, '_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.stopped.get() || self.request.check_cancelled().is_err() {
            self.stopped.set(true);
            return Ok(0);
        }
        let mut written = 0;
        if self.pending_pos < BLOCK_BYTES {
            let count = (BLOCK_BYTES - self.pending_pos).min(out.len());
            out[..count].copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + count]);
            self.pending_pos += count;
            written += count;
        }
        while written < out.len() && self.next_block < self.total_blocks {
            if self.next_block.is_multiple_of(256)
                && (self.stopped.get() || self.request.check_cancelled().is_err())
            {
                self.stopped.set(true);
                return Ok(written);
            }
            let block = encode_block(self.size, self.rgba, self.next_block, self.has_alpha);
            self.next_block += 1;
            let remaining = out.len() - written;
            if remaining >= BLOCK_BYTES {
                out[written..written + BLOCK_BYTES].copy_from_slice(&block);
                written += BLOCK_BYTES;
            } else {
                out[written..].copy_from_slice(&block[..remaining]);
                self.pending = block;
                self.pending_pos = remaining;
                written = out.len();
            }
        }
        Ok(written)
    }
}

struct FrameWriter<'a, 'b> {
    output: &'b mut BoundedOutput<'a>,
    stopped: &'b Cell<bool>,
}

impl Write for FrameWriter<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.stopped.get() && self.output.write_all(bytes).is_err() {
            self.stopped.set(true);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
