use std::sync::Arc;

use super::{BinaryReader, ReadControls};
use crate::{CancellationToken, ImportError, ImportLimits, SharedByteBudget, SourceLocation};

/// Reads a binary value from the current position in a [`BinaryReader`].
///
/// Numeric primitives and fixed arrays of copyable, defaultable binary values
/// are supported out of the box. Enable `binary-derive` to derive this trait for
/// named structs. Implementations that allocate should use the reader's
/// managed operations to share its byte budget. Handwritten record readers
/// can use [`BinaryReader::read_record`] for the same transactional behavior
/// as the derive.
pub trait BinaryRead: Sized {
    /// Reads one value using the reader's current byte order.
    fn read_from(reader: &mut BinaryReader<'_>) -> Result<Self, ImportError>;
}

/// Byte order used by [`BinaryRead`] implementations for numeric primitives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryEndian {
    /// Least significant byte first, the default for a new reader.
    Little,
    /// Most significant byte first.
    Big,
}

impl BinaryReader<'_> {
    /// Shares the caller's allocation budget and cancellation flag with managed
    /// reads, including nested records and sub-readers.
    ///
    /// Without this configuration, managed reads start with the default import
    /// total byte limit. Call this before reading records in a format plugin.
    #[must_use]
    pub fn with_budget(mut self, budget: SharedByteBudget, cancel: CancellationToken) -> Self {
        self.controls = Some(Arc::new(ReadControls { budget, cancel }));
        self
    }

    /// Sets the maximum nesting depth for managed record and array reads.
    ///
    /// Each record and nonempty counted array adds one level. The default is
    /// [`ImportLimits::max_depth`] from [`ImportLimits::default`].
    #[must_use]
    pub const fn with_max_depth(mut self, maximum: usize) -> Self {
        self.max_depth = Some(maximum);
        self
    }

    /// Reads one record as a transaction under the current controls.
    ///
    /// Success advances the cursor and retains the bytes charged by managed
    /// reads. Failure leaves the cursor and byte budget unchanged by this
    /// record, including its successful nested reads. Bytes charged directly
    /// or by independent readers are not rolled back. Return parsed values
    /// from the callback rather than retaining them outside the transaction.
    pub fn read_record<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        self.transact(None, |reader| {
            reader.enter_depth()?;
            read(reader)
        })
    }

    /// Runs a read with the specified byte order, restoring the previous order
    /// on success or error. The explicitly endian-named read methods are unaffected.
    pub fn with_endian<T>(
        &mut self,
        endian: BinaryEndian,
        read: impl FnOnce(&mut Self) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        let previous = std::mem::replace(&mut self.endian, endian);
        let result = read(self);
        self.endian = previous;
        result
    }

    /// Checks the caller's cancellation flag, if provided.
    pub fn check_cancelled(&self) -> Result<(), ImportError> {
        if let Some(controls) = &self.controls {
            crate::control::check_cancelled(&controls.cancel)?;
        }
        Ok(())
    }

    /// Describes an invalid field, from its start to the current absolute offset.
    pub fn invalid_since(&self, start: usize, message: impl Into<String>) -> ImportError {
        let end = self.position();
        ImportError::invalid_at(
            message,
            SourceLocation {
                byte_span: Some(start.min(end)..end),
                ..SourceLocation::default()
            },
        )
    }

    /// Checks the next bytes against a required file signature.
    pub fn expect_magic(&mut self, signature: &[u8]) -> Result<(), ImportError> {
        let start = self.position();
        if self.read_slice(signature.len())? != signature {
            return Err(self.invalid_since(start, "unexpected binary file signature"));
        }
        Ok(())
    }

    /// Reads a bounded array of records against the reader's shared budget and
    /// cancellation flag. Extra storage owned by individual records is charged
    /// separately by their managed reads.
    pub fn read_counted<T: BinaryRead>(
        &mut self,
        count: usize,
        maximum: usize,
    ) -> Result<Vec<T>, ImportError> {
        self.read_vector(count, maximum, None, T::read_from)
    }

    pub(super) fn controls(&mut self) -> &Arc<ReadControls> {
        self.controls.get_or_insert_with(|| {
            Arc::new(ReadControls {
                budget: SharedByteBudget::new(ImportLimits::default().max_total_bytes),
                cancel: CancellationToken::new(),
            })
        })
    }
}

#[cfg(feature = "encoding_rs")]
impl BinaryReader<'_> {
    /// Decodes a fixed-width, NUL-terminated string in a UTF-8 or legacy
    /// ASCII-compatible encoding. Padding is consumed and malformed text is
    /// rejected. The allocation is charged to the reader's shared budget.
    /// On failure, the reader remains at the start of the field.
    pub fn read_fixed_string(
        &mut self,
        length: usize,
        encoding: crate::util::text::TextEncoding,
    ) -> Result<String, ImportError> {
        use encoding_rs::{DecoderResult, UTF_8};

        const RESOURCE: &str = "binary string";
        self.transact(None, |reader| {
            let start = reader.position();
            let encoding = encoding.codec();
            if !encoding.is_ascii_compatible() {
                return Err(reader
                    .invalid_since(start, "fixed strings require an ASCII-compatible encoding"));
            }
            let bytes = reader.read_fixed_cstr(length)?;
            let text = (encoding == UTF_8 || bytes.is_ascii())
                .then(|| {
                    std::str::from_utf8(bytes)
                        .map_err(|_| reader.invalid_since(start, "invalid UTF-8 binary string"))
                })
                .transpose()?;
            let mut decoder = encoding.new_decoder_without_bom_handling();
            let capacity = match text {
                Some(text) => text.len(),
                None => decoder
                    .max_utf8_buffer_length_without_replacement(bytes.len())
                    .ok_or_else(|| {
                        reader.invalid_since(start, "binary string byte count overflow")
                    })?,
            };
            reader.reserve_bytes(RESOURCE, capacity as u64)?;
            let mut output = String::new();
            output
                .try_reserve_exact(capacity)
                .map_err(|_| ImportError::allocation(RESOURCE, capacity))?;
            if let Some(text) = text {
                output.push_str(text);
            } else if decoder
                .decode_to_string_without_replacement(bytes, &mut output, true)
                .0
                != DecoderResult::InputEmpty
            {
                return Err(reader
                    .invalid_since(start, format!("invalid {} binary string", encoding.name())));
            }
            Ok(output)
        })
    }
}

macro_rules! numeric_reads {
    ($(($ty:ty, $little:ident, $big:ident)),+ $(,)?) => {
        $(
            impl BinaryRead for $ty {
                fn read_from(reader: &mut BinaryReader<'_>) -> Result<Self, ImportError> {
                    match reader.endian {
                        BinaryEndian::Little => reader.$little(),
                        BinaryEndian::Big => reader.$big(),
                    }
                }
            }
        )+
    };
}

numeric_reads!(
    (u8, read_u8, read_u8),
    (i8, read_i8, read_i8),
    (u16, read_u16_le, read_u16_be),
    (i16, read_i16_le, read_i16_be),
    (u32, read_u32_le, read_u32_be),
    (i32, read_i32_le, read_i32_be),
    (u64, read_u64_le, read_u64_be),
    (i64, read_i64_le, read_i64_be),
    (f32, read_f32_le, read_f32_be),
    (f64, read_f64_le, read_f64_be),
);

impl<T: BinaryRead + Copy + Default, const N: usize> BinaryRead for [T; N] {
    fn read_from(reader: &mut BinaryReader<'_>) -> Result<Self, ImportError> {
        let mut values = [T::default(); N];
        for (index, value) in values.iter_mut().enumerate() {
            if index.is_multiple_of(256) {
                reader.check_cancelled()?;
            }
            *value = T::read_from(reader)?;
        }
        Ok(values)
    }
}
