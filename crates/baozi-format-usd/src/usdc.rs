//! Reader for OpenUSD Crate layer versions 0.8.0, 0.9.0, 0.10.0, and 0.11.0.
//!
//! Wire layout follows Pixar OpenUSD v25.11, `pxr/usd/sdf/crateFile.{h,cpp}`.

mod compression;
mod structure;
mod values;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod versions;

use std::borrow::Cow;
use std::mem::size_of;

use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::layer::{Layer, Name};

pub(crate) fn read<'a>(
    bytes: &'a [u8],
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Layer<'a>, ImportError> {
    ctx.check_cancelled()?;
    ImportLimits::check_bytes(
        "USDC layer bytes",
        bytes.len() as u64,
        ctx.limits().max_file_bytes,
    )?;
    let (sections, body) = structure::Sections::read(bytes, ctx)?;
    let tables = structure::Tables::read(sections, body, ctx)?;
    tables.layer(budget, ctx)
}

fn invalid(message: &'static str) -> ImportError {
    ImportError::invalid_data(message)
}

fn size(count: usize, width: usize) -> Result<usize, ImportError> {
    count
        .checked_mul(width)
        .ok_or_else(|| invalid("USDC byte count overflow"))
}

fn hash_bytes<T>(count: usize) -> Result<u64, ImportError> {
    if count == 0 {
        return Ok(0);
    }
    // Include vacant buckets, their control bytes, and padding for small tables.
    let bytes = size(count.max(4), 2 * (size_of::<T>() + 1))?;
    bytes
        .checked_add(32)
        .map(|bytes| bytes as u64)
        .ok_or_else(|| invalid("USDC hash table size overflow"))
}

/// Checkpoints keep even a single long string, literal, or LZ4 match cancellable.
const BYTE_STEP: usize = 16 * 1024;
const ROW_STEP: usize = 256;

fn checkpoint(ctx: &ImportContext<'_>, row: usize) -> Result<(), ImportError> {
    if row.is_multiple_of(ROW_STEP) {
        ctx.check_cancelled()?;
    }
    Ok(())
}

struct Scratch<T> {
    rows: Vec<T>,
    _reservation: ByteReservation,
}

impl<T> Scratch<T> {
    fn new(
        count: usize,
        resource: &'static str,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let reservation = ctx.reserve_bytes(resource, size(count, size_of::<T>())? as u64)?;
        let mut rows = Vec::new();
        try_reserve_exact(&mut rows, count, resource)?;
        Ok(Self {
            rows,
            _reservation: reservation,
        })
    }

    fn filled(
        count: usize,
        value: T,
        resource: &'static str,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError>
    where
        T: Copy,
    {
        let mut scratch = Self::new(count, resource, ctx)?;
        while scratch.rows.len() < count {
            ctx.check_cancelled()?;
            scratch
                .rows
                .resize((scratch.rows.len() + ROW_STEP).min(count), value);
        }
        Ok(scratch)
    }
}

fn owned_name<'a>(
    text: &str,
    suffix: &str,
    ctx: &ImportContext<'_>,
) -> Result<Name<'a>, ImportError> {
    let length = text
        .len()
        .checked_add(suffix.len())
        .ok_or_else(|| invalid("USDC name length overflow"))?;
    let reservation = ctx.reserve_bytes("USDC layer strings", length as u64)?;
    let mut name = String::new();
    name.try_reserve_exact(length)
        .map_err(|_| ImportError::allocation("USDC layer strings", length))?;
    append_text(&mut name, text, ctx)?;
    name.push_str(suffix);
    reservation.commit();
    Ok(Cow::Owned(name))
}

fn append_text(
    out: &mut String,
    mut text: &str,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    while !text.is_empty() {
        ctx.check_cancelled()?;
        let mut end = BYTE_STEP.min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let (chunk, rest) = text.split_at(end);
        out.push_str(chunk);
        text = rest;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn remaining(self) -> usize {
        self.bytes.len() - self.position
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], ImportError> {
        let end = self
            .position
            .checked_add(count)
            .ok_or_else(|| invalid("USDC cursor overflow"))?;
        let data = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| invalid("truncated USDC data"))?;
        self.position = end;
        Ok(data)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], ImportError> {
        let mut data = [0; N];
        data.copy_from_slice(self.take(N)?);
        Ok(data)
    }

    fn u8(&mut self) -> Result<u8, ImportError> {
        Ok(self.fixed::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, ImportError> {
        Ok(u16::from_le_bytes(self.fixed()?))
    }

    fn u32(&mut self) -> Result<u32, ImportError> {
        Ok(u32::from_le_bytes(self.fixed()?))
    }

    fn u64(&mut self) -> Result<u64, ImportError> {
        Ok(u64::from_le_bytes(self.fixed()?))
    }

    fn count(&mut self) -> Result<usize, ImportError> {
        usize::try_from(self.u64()?)
            .map_err(|_| invalid("USDC count or offset exceeds the target address space"))
    }

    fn slice(&mut self) -> Result<&'a [u8], ImportError> {
        let length = self.count()?;
        self.take(length)
    }

    fn forward(&mut self) -> Result<(), ImportError> {
        let offset = self
            .count()?
            .checked_sub(8)
            .ok_or_else(|| invalid("invalid USDC forward value offset"))?;
        self.take(offset)?;
        Ok(())
    }

    fn finish(self) -> Result<(), ImportError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(invalid("trailing bytes in USDC section or block"))
        }
    }
}
