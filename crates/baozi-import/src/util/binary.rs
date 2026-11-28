//! Bounded reads of binary slices and endian-aware fields.

use crate::{ImportError, SourceLocation};

/// Reads binary fields from a byte slice, tracking the current byte offset.
/// Failed reads and skips report the requested byte span and leave the offset unchanged.
#[derive(Debug, Clone)]
pub struct BinaryReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

macro_rules! endian_reads {
    ($(($ty:ty, $read_le:ident, $read_be:ident)),+ $(,)?) => {
        $(
            #[doc = concat!("Reads a little-endian `", stringify!($ty), "`.")]
            pub fn $read_le(&mut self) -> Result<$ty, ImportError> {
                Ok(<$ty>::from_le_bytes(self.read_array()?))
            }

            #[doc = concat!("Reads a big-endian `", stringify!($ty), "`.")]
            pub fn $read_be(&mut self) -> Result<$ty, ImportError> {
                Ok(<$ty>::from_be_bytes(self.read_array()?))
            }
        )+
    };
}

impl<'a> BinaryReader<'a> {
    /// Reads from the beginning of the supplied slice.
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    /// Returns the byte offset of the next read.
    pub const fn position(&self) -> usize {
        self.position
    }

    /// Returns the number of bytes still available.
    pub const fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }

    /// Borrows all unread bytes without advancing the reader.
    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.bytes[self.position..]
    }

    /// Returns whether the reader has consumed all input.
    pub const fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Borrows the next `length` bytes and advances the reader.
    pub fn read_slice(&mut self, length: usize) -> Result<&'a [u8], ImportError> {
        let start = self.position;
        if length > self.remaining() {
            return Err(ImportError::invalid_at(
                format!(
                    "cannot read {length} bytes at offset {start} ({} bytes remaining)",
                    self.remaining()
                ),
                SourceLocation {
                    byte_span: Some(start..start.saturating_add(length)),
                    ..SourceLocation::default()
                },
            ));
        }
        let end = start + length;
        self.position = end;
        Ok(&self.bytes[start..end])
    }

    /// Advances the reader by `length` bytes.
    pub fn skip(&mut self, length: usize) -> Result<(), ImportError> {
        self.read_slice(length).map(|_| ())
    }

    /// Reads an unsigned byte.
    pub fn read_u8(&mut self) -> Result<u8, ImportError> {
        Ok(u8::from_ne_bytes(self.read_array()?))
    }

    /// Reads a signed byte.
    pub fn read_i8(&mut self) -> Result<i8, ImportError> {
        Ok(i8::from_ne_bytes(self.read_array()?))
    }

    endian_reads!(
        (u16, read_u16_le, read_u16_be),
        (i16, read_i16_le, read_i16_be),
        (u32, read_u32_le, read_u32_be),
        (i32, read_i32_le, read_i32_be),
        (u64, read_u64_le, read_u64_be),
        (i64, read_i64_le, read_i64_be),
        (f32, read_f32_le, read_f32_be),
        (f64, read_f64_le, read_f64_be),
    );

    /// Reads the next `N` bytes into an array and advances the reader.
    pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N], ImportError> {
        let slice = self.read_slice(N)?;
        let mut bytes = [0; N];
        bytes.copy_from_slice(slice);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImportErrorKind;

    #[test]
    fn slices_arrays_and_skips_advance_by_the_requested_length() {
        let mut reader = BinaryReader::new(b"fixture");
        assert_eq!(reader.remaining_slice(), b"fixture");
        assert!(!reader.is_empty());
        assert_eq!(reader.read_array::<0>().unwrap(), []);
        assert_eq!(reader.position(), 0);
        assert_eq!(reader.read_slice(3).unwrap(), b"fix");
        assert_eq!(reader.read_array::<2>().unwrap(), *b"tu");
        assert_eq!(reader.remaining(), 2);
        assert_eq!(reader.remaining_slice(), b"re");
        reader.skip(2).unwrap();
        assert_eq!(reader.position(), 7);
        assert_eq!(reader.remaining_slice(), b"");
        assert!(reader.is_empty());
        assert_eq!(reader.read_slice(0).unwrap(), b"");
    }

    #[test]
    fn failed_reads_report_the_requested_span_without_advancing() {
        let mut reader = BinaryReader::new(b"abc");
        reader.skip(1).unwrap();
        for (length, end) in [(3, 4), (usize::MAX, usize::MAX)] {
            let error = reader.read_slice(length).unwrap_err();
            let ImportErrorKind::InvalidData {
                location: Some(location),
                ..
            } = error.kind()
            else {
                panic!("expected an out-of-bounds byte span, got {error:?}");
            };
            assert_eq!(location.byte_span, Some(1..end));
            assert_eq!(reader.position(), 1);
        }
        assert_eq!(reader.read_array::<2>().unwrap(), *b"bc");
    }

    #[test]
    fn numeric_fields_use_the_requested_endianness() {
        let mut reader = BinaryReader::new(&[
            0xff, 0xfe, 0x01, 0x02, 0x01, 0x02, 0xff, 0xff, 0xff, 0xfe, 0x3f, 0x80, 0, 0, 0, 0, 0,
            0, 0, 0, 0x04, 0x40,
        ]);
        assert_eq!(reader.read_u8().unwrap(), 255);
        assert_eq!(reader.read_i8().unwrap(), -2);
        assert_eq!(reader.read_u16_le().unwrap(), 0x0201);
        assert_eq!(reader.read_u16_be().unwrap(), 0x0102);
        assert_eq!(reader.read_i32_be().unwrap(), -2);
        assert_eq!(reader.read_f32_be().unwrap().to_bits(), 1.0_f32.to_bits());
        assert_eq!(reader.read_f64_le().unwrap().to_bits(), 2.5_f64.to_bits());
        assert_eq!(reader.remaining(), 0);
    }
}
