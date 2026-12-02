//! Writes an OpenUSD Crate 0.8 layer in one forward pass.
//!
//! Value payloads precede six structural sections and the table of contents.
//! Structural tables intern tokens, strings, paths, and identical field records.

mod encode;
mod lz4;
mod paths;
mod tables;
mod values;

#[cfg(test)]
mod tests;

use std::io::Write;

use baozi_export::{ExportContext, ExportError};

use super::layer::Layer;
use encode::Plan;

const BOOTSTRAP_SIZE: u64 = 88;
const BYTE_STEP: usize = 16 * 1024;
const ROW_STEP: usize = 256;
const SECTION_NAMES: [&[u8]; 6] = [
    b"TOKENS",
    b"STRINGS",
    b"FIELDS",
    b"FIELDSETS",
    b"PATHS",
    b"SPECS",
];

pub(super) fn write(
    layer: &Layer,
    ctx: &ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    // Plan absolute offsets before writing the bootstrap so the sink need not support seeks.
    let Plan { body, tables } = Plan::new(layer, ctx)?;
    let sections = tables.encode(ctx)?;
    let mut toc_offset = body.end();
    let mut starts = [0; SECTION_NAMES.len()];
    for (start, section) in starts.iter_mut().zip(&sections) {
        *start = toc_offset;
        toc_offset = advance(toc_offset, section.len() as u64)?;
    }
    let file_end = advance(toc_offset, 8 + 32 * SECTION_NAMES.len() as u64)?;

    let mut bootstrap = [0; BOOTSTRAP_SIZE as usize];
    bootstrap[..16].copy_from_slice(b"PXR-USDC\0\x08\0\0\0\0\0\0");
    bootstrap[16..24].copy_from_slice(&toc_offset.to_le_bytes());
    let mut output = Output {
        writer,
        ctx,
        position: 0,
    };
    output.bytes(&bootstrap)?;
    body.write(&mut output)?;
    for (start, section) in starts.into_iter().zip(&sections) {
        output.at(start)?;
        output.bytes(section)?;
    }
    output.at(toc_offset)?;
    output.word(SECTION_NAMES.len() as u64)?;
    for ((name, start), section) in SECTION_NAMES.into_iter().zip(starts).zip(&sections) {
        // Each TOC record holds a NUL-padded 16-byte name followed by offset and length.
        let mut entry = [0; 32];
        entry[..name.len()].copy_from_slice(name);
        entry[16..24].copy_from_slice(&start.to_le_bytes());
        entry[24..].copy_from_slice(&(section.len() as u64).to_le_bytes());
        output.bytes(&entry)?;
    }
    output.at(file_end)?;
    ctx.check_cancelled()
}

struct Output<'a, 'options> {
    writer: &'a mut dyn Write,
    ctx: &'a ExportContext<'options>,
    position: u64,
}

impl Output<'_, '_> {
    fn at(&self, expected: u64) -> Result<(), ExportError> {
        if self.position != expected {
            return Err(invalid("USDC output does not match the planned offsets"));
        }
        Ok(())
    }

    fn align(&mut self) -> Result<(), ExportError> {
        let padding = self.position.wrapping_neg() & 7;
        self.bytes(&[0; 8][..padding as usize])
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), ExportError> {
        self.position = advance(self.position, bytes.len() as u64)?;
        for chunk in bytes.chunks(BYTE_STEP) {
            self.ctx.check_cancelled()?;
            self.writer.write_all(chunk)?;
        }
        Ok(())
    }

    fn word(&mut self, word: u64) -> Result<(), ExportError> {
        self.bytes(&word.to_le_bytes())
    }

    fn words<const WIDTH: usize>(
        &mut self,
        words: impl IntoIterator<Item = [u8; WIDTH]>,
    ) -> Result<(), ExportError> {
        let mut buffer = [0; BYTE_STEP];
        let mut used = 0;
        for word in words {
            if used + WIDTH > buffer.len() {
                self.bytes(&buffer[..used])?;
                used = 0;
            }
            buffer[used..used + WIDTH].copy_from_slice(&word);
            used += WIDTH;
        }
        self.bytes(&buffer[..used])
    }
}

fn advance(position: u64, size: u64) -> Result<u64, ExportError> {
    position
        .checked_add(size)
        .filter(|end| i64::try_from(*end).is_ok())
        .ok_or_else(|| invalid("USDC byte offset overflow"))
}

fn index(count: usize) -> Result<u32, ExportError> {
    u32::try_from(count)
        .ok()
        // Preserve the all-ones sentinel used to terminate field sets.
        .filter(|&index| index != u32::MAX)
        .ok_or_else(|| invalid("USDC table index overflow"))
}

fn reserve<T>(buffer: &mut Vec<T>, additional: usize) -> Result<(), ExportError> {
    buffer
        .try_reserve(additional)
        .map_err(|_| invalid("USDC table or payload is too large"))
}

fn checkpoint(ctx: &ExportContext<'_>, row: usize) -> Result<(), ExportError> {
    if row.is_multiple_of(ROW_STEP) {
        ctx.check_cancelled()?;
    }
    Ok(())
}

fn invalid(message: &'static str) -> ExportError {
    ExportError::invalid_data(message)
}
