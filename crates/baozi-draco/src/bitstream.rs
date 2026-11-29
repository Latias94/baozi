use baozi_import::ImportError;

use crate::invalid;

/// Borrowed, byte-aligned reads for Draco 2.2 preflight.
#[derive(Clone, Copy)]
pub(crate) struct Stream<'a>(&'a [u8]);

impl<'a> Stream<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    pub(crate) fn remaining(self) -> &'a [u8] {
        self.0
    }

    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], ImportError> {
        let (head, tail) = self
            .0
            .split_at_checked(len)
            .ok_or_else(|| invalid("truncated stream"))?;
        self.0 = tail;
        Ok(head)
    }

    pub(crate) fn byte(&mut self) -> Result<u8, ImportError> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn i32(&mut self) -> Result<i32, ImportError> {
        Ok(i32::from_le_bytes(
            self.take(4)?
                .try_into()
                .map_err(|_| invalid("truncated i32"))?,
        ))
    }

    fn varint(&mut self, bits: u32) -> Result<u64, ImportError> {
        let mut value = 0;
        for shift in (0..bits).step_by(7) {
            let byte = self.byte()?;
            let part = u64::from(byte & 0x7f);
            if part >= (1 << (bits - shift).min(7)) {
                break;
            }
            value |= part << shift;
            if byte < 0x80 {
                return Ok(value);
            }
        }
        Err(invalid("varint overflow"))
    }

    pub(crate) fn count(&mut self) -> Result<usize, ImportError> {
        Ok(self.varint(32)? as usize)
    }

    pub(crate) fn block(&mut self) -> Result<&'a [u8], ImportError> {
        let len = usize::try_from(self.varint(64)?).map_err(|_| invalid("block size overflow"))?;
        self.take(len)
    }
}
