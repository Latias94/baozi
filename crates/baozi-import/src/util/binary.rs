use crate::ImportError;

/// Reads binary fields from a byte slice, tracking the current byte offset.
/// Failed reads and skips leave the offset unchanged.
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
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    pub const fn position(&self) -> usize {
        self.position
    }

    pub const fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }

    /// Borrows the next `length` bytes and advances the reader.
    pub fn read_slice(&mut self, length: usize) -> Result<&'a [u8], ImportError> {
        let start = self.position;
        let end = start
            .checked_add(length)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| {
                ImportError::invalid_data(format!(
                    "cannot read {length} bytes at offset {start} ({} bytes remaining)",
                    self.remaining()
                ))
            })?;
        self.position = end;
        Ok(&self.bytes[start..end])
    }

    /// Advances the reader by `length` bytes.
    pub fn skip(&mut self, length: usize) -> Result<(), ImportError> {
        self.read_slice(length).map(|_| ())
    }

    pub fn read_u8(&mut self) -> Result<u8, ImportError> {
        Ok(u8::from_ne_bytes(self.read_array()?))
    }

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

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], ImportError> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.read_slice(N)?);
        Ok(bytes)
    }
}
