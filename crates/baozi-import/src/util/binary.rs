//! Bounded reads of binary slices and endian-aware fields.

use std::sync::Arc;

use baozi_core::{Mat4, Quat, Vec2, Vec3};

use crate::{
    CancellationToken, ImportError, ImportLimits, SharedByteBudget, SourceLocation,
    try_reserve_exact,
};

mod read;
mod transaction;

use transaction::ChargeScope;

#[cfg(feature = "binary-derive")]
#[doc = include_str!("../../tests/binary_derive_ui.md")]
pub use baozi_binary_derive::BinaryRead;
pub use read::{BinaryEndian, BinaryRead};

/// Reads binary fields from a byte slice, tracking the current byte offset.
/// Failed slice reads and skips report the requested byte span and leave the offset unchanged.
///
/// Clones have independent cursors and share the original's controls. Clones
/// and sub-readers made inside a read transaction join its byte accounting
/// until that transaction ends.
#[derive(Debug, Clone)]
pub struct BinaryReader<'a> {
    bytes: &'a [u8],
    start: usize,
    position: usize,
    endian: BinaryEndian,
    controls: Option<Arc<ReadControls>>,
    charges: Option<ChargeScope>,
    depth: usize,
    max_depth: Option<usize>,
}

#[derive(Debug)]
struct ReadControls {
    budget: SharedByteBudget,
    cancel: CancellationToken,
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
        Self {
            bytes,
            start: 0,
            position: 0,
            endian: BinaryEndian::Little,
            controls: None,
            charges: None,
            depth: 0,
            max_depth: None,
        }
    }

    /// Returns the offset of the next read from the original input, including in a sub-reader.
    pub const fn position(&self) -> usize {
        self.start + self.position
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
        if length > self.remaining() {
            let start = self.position();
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
        let start = self.position;
        let end = start + length;
        self.position = end;
        Ok(&self.bytes[start..end])
    }

    /// Advances the reader by `length` bytes.
    pub fn skip(&mut self, length: usize) -> Result<(), ImportError> {
        self.read_slice(length).map(|_| ())
    }

    /// Advances by `length` bytes and returns an independent reader limited to those bytes.
    /// Errors from the sub-reader report absolute offsets in the original input.
    pub fn sub_reader(&mut self, length: usize) -> Result<Self, ImportError> {
        let start = self.position();
        let bytes = self.read_slice(length)?;
        Ok(Self {
            bytes,
            start,
            position: 0,
            ..self.clone()
        })
    }

    /// Reads a fixed-width field and returns its bytes before the first NUL, if any.
    /// The full field is consumed. Text decoding is left to the format.
    pub fn read_fixed_cstr(&mut self, length: usize) -> Result<&'a [u8], ImportError> {
        let field = self.read_slice(length)?;
        Ok(&field[..memchr::memchr(0, field).unwrap_or(field.len())])
    }

    /// Reads little-endian `f32` components in XY order.
    pub fn read_vec2_le(&mut self) -> Result<Vec2, ImportError> {
        Ok(Vec2::from_array(self.f32_components()?))
    }

    /// Reads little-endian `f32` components in XYZ order.
    pub fn read_vec3_le(&mut self) -> Result<Vec3, ImportError> {
        Ok(Vec3::from_array(self.f32_components()?))
    }

    /// Reads a little-endian `f32` quaternion in XYZW order without normalizing it.
    pub fn read_quat_le(&mut self) -> Result<Quat, ImportError> {
        Ok(Quat::from_array(self.f32_components()?))
    }

    /// Reads three rows of four little-endian `f32` values, including the translation column.
    /// The implicit bottom row is `[0, 0, 0, 1]`.
    pub fn read_mat3x4_le(&mut self) -> Result<Mat4, ImportError> {
        let values: [f32; 12] = self.f32_components()?;
        Ok(Mat4::from_cols_array_2d(std::array::from_fn(|column| {
            [
                values[column],
                values[4 + column],
                values[8 + column],
                [0.0, 0.0, 0.0, 1.0][column],
            ]
        })))
    }

    /// Reads four columns of four little-endian `f32` values in column-major order.
    pub fn read_mat4_le(&mut self) -> Result<Mat4, ImportError> {
        let values: [f32; 16] = self.f32_components()?;
        Ok(Mat4::from_cols_array_2d(std::array::from_fn(|column| {
            std::array::from_fn(|row| values[4 * column + row])
        })))
    }

    fn f32_components<const N: usize>(&mut self) -> Result<[f32; N], ImportError> {
        let bytes = self.read_slice(N * size_of::<f32>())?;
        let (components, _) = bytes.as_chunks::<4>();
        Ok(std::array::from_fn(|index| {
            f32::from_le_bytes(components[index])
        }))
    }

    /// Reads `count` values under the supplied count limit, byte budget and cancellation flag.
    ///
    /// These controls also apply to managed reads in the callback, overriding the
    /// reader's usual controls for this array. The budget reserves the declared
    /// storage (at least one byte per element), but capacity grows as values
    /// are decoded. On failure the cursor and the managed charges are rolled
    /// back. A callback that allocates directly must budget those bytes separately.
    pub fn read_vec_bounded<T>(
        &mut self,
        count: usize,
        max_count: usize,
        budget: &SharedByteBudget,
        cancel: &CancellationToken,
        read: impl FnMut(&mut Self) -> Result<T, ImportError>,
    ) -> Result<Vec<T>, ImportError> {
        self.read_vector(
            count,
            max_count,
            Some(Arc::new(ReadControls {
                budget: budget.clone(),
                cancel: cancel.clone(),
            })),
            read,
        )
    }

    fn read_vector<T>(
        &mut self,
        count: usize,
        max_count: usize,
        controls: Option<Arc<ReadControls>>,
        mut read: impl FnMut(&mut Self) -> Result<T, ImportError>,
    ) -> Result<Vec<T>, ImportError> {
        const RESOURCE: &str = "binary array";
        self.transact(controls, |reader| {
            ImportLimits::check_count("binary array elements", count, max_count)?;
            let mut values = Vec::new();
            if count == 0 {
                return Ok(values);
            }
            reader.enter_depth()?;
            let element_bytes = size_of::<T>().max(1);
            let length = (count as u64)
                .checked_mul(element_bytes as u64)
                .ok_or_else(|| ImportError::invalid_data("binary array byte count overflow"))?;
            reader.reserve_bytes(RESOURCE, length)?;
            let initial_capacity = initial_array_capacity(element_bytes);
            for index in 0..count {
                if index.is_multiple_of(256) {
                    reader.check_cancelled()?;
                }
                let value = read(reader)?;
                let capacity = values.capacity();
                if values.len() == capacity {
                    let next = capacity.saturating_mul(2).max(initial_capacity).min(count);
                    try_reserve_exact(&mut values, next - capacity, RESOURCE)?;
                }
                values.push(value);
            }
            Ok(values)
        })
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

fn initial_array_capacity(element_bytes: usize) -> usize {
    (16 * 1024 / element_bytes).clamp(1, 4096)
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

    #[test]
    fn sub_reader_retains_offsets_and_fixed_strings_consume_padding() {
        let mut reader = BinaryReader::new(b"head\0x\0\0abcdend");
        reader.skip(4).unwrap();
        let mut record = reader.sub_reader(8).unwrap();
        assert_eq!(reader.position(), 12);
        assert_eq!(record.position(), 4);
        assert_eq!(record.read_fixed_cstr(4).unwrap(), b"");
        assert_eq!(record.read_fixed_cstr(4).unwrap(), b"abcd");
        let error = record.sub_reader(4).unwrap_err();
        let ImportErrorKind::InvalidData {
            location: Some(location),
            ..
        } = error.kind()
        else {
            panic!("expected a byte span")
        };
        assert_eq!(location.byte_span, Some(12..16));
        assert_eq!(reader.read_slice(3).unwrap(), b"end");
    }

    #[test]
    fn geometry_readers_preserve_authored_component_and_matrix_order() {
        let mut values = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
        values.extend([1.0, 0.0, 0.0, 6.0, 0.0, 1.0, 0.0, 7.0, 0.0, 0.0, 1.0, 8.0]);
        let matrix = [
            [2.0, 3.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [5.0, 6.0, 7.0, 1.0],
        ];
        values.extend(matrix.into_iter().flatten());
        let bytes: Vec<_> = values.into_iter().flat_map(f32::to_le_bytes).collect();
        let mut reader = BinaryReader::new(&bytes);
        assert_eq!(reader.read_vec2_le().unwrap().to_array(), [1.0, 2.0]);
        assert_eq!(reader.read_vec3_le().unwrap().to_array(), [3.0, 4.0, 5.0]);
        assert_eq!(
            reader.read_quat_le().unwrap().to_array(),
            [6.0, 7.0, 8.0, 9.0]
        );
        assert_eq!(
            reader.read_mat3x4_le().unwrap().columns[3],
            [6.0, 7.0, 8.0, 1.0]
        );
        assert_eq!(reader.read_mat4_le().unwrap().columns, matrix);
        assert!(reader.is_empty());
    }

    #[test]
    fn truncated_vector_reports_eof_before_reserving_its_declared_capacity() {
        let beyond_vec_capacity = isize::MAX as usize / size_of::<u32>() + 1;
        for count in [1_000_000, beyond_vec_capacity] {
            let budget = SharedByteBudget::new(count as u64 * size_of::<u32>() as u64);
            let mut reader = BinaryReader::new(&[0; 4]);
            let error = reader
                .read_vec_bounded(count, count, &budget, &CancellationToken::new(), |reader| {
                    reader.read_u32_le()
                })
                .unwrap_err();
            let ImportErrorKind::InvalidData {
                location: Some(location),
                ..
            } = error.kind()
            else {
                panic!("expected a truncated binary array, got {error:?}");
            };
            assert_eq!(location.byte_span, Some(4..8));
            assert_eq!((reader.position(), budget.used()), (0, 0));
        }
    }

    #[test]
    fn bounded_vector_can_grow_to_its_full_count() {
        let mut bytes = [1; 4097];
        bytes[4096] = 2;
        let count = bytes.len();
        let budget = SharedByteBudget::new(count as u64);
        let mut reader = BinaryReader::new(&bytes);
        let values = reader
            .read_vec_bounded(count, count, &budget, &CancellationToken::new(), |reader| {
                reader.read_u8()
            })
            .unwrap();
        assert_eq!(values, bytes);
        assert!(reader.is_empty());
        assert_eq!(budget.used(), count as u64);
    }

    #[test]
    fn truncated_wide_entries_do_not_trigger_large_initial_allocations() {
        const WIDTH: usize = 4096;
        const COUNT: usize = 64;
        assert_eq!(initial_array_capacity(WIDTH), 4);
        assert_eq!(initial_array_capacity(32_768), 1);

        let budget = SharedByteBudget::new((COUNT * WIDTH) as u64);
        let mut reader = BinaryReader::new(&[0; WIDTH]);
        let error = reader
            .read_vec_bounded(
                COUNT,
                COUNT,
                &budget,
                &CancellationToken::new(),
                BinaryReader::read_array::<WIDTH>,
            )
            .unwrap_err();
        assert_eq!(error.location().unwrap().byte_span, Some(WIDTH..2 * WIDTH));
        assert_eq!((reader.position(), budget.used()), (0, 0));
    }

    #[test]
    fn counted_arrays_bound_recursion_in_handwritten_elements() {
        #[derive(Debug)]
        struct Entry;

        impl BinaryRead for Entry {
            fn read_from(reader: &mut BinaryReader<'_>) -> Result<Self, ImportError> {
                let count = reader.read_u8()?;
                reader.read_counted::<Self>(usize::from(count), 1)?;
                Ok(Self)
            }
        }

        let budget = SharedByteBudget::new(16);
        let mut reader = BinaryReader::new(&[1, 1, 0])
            .with_max_depth(2)
            .with_budget(budget.clone(), CancellationToken::new());
        let error = reader.read_counted::<Entry>(1, 1).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "binary nesting depth",
                actual: 3,
                maximum: 2,
            }
        ));
        assert_eq!((reader.position(), budget.used()), (0, 0));
    }

    #[test]
    fn zero_sized_elements_still_cost_at_least_one_byte_each() {
        let budget = SharedByteBudget::new(3);
        let mut reader = BinaryReader::new(&[]);
        let mut calls = 0;
        let error = reader
            .read_vec_bounded(4, 4, &budget, &CancellationToken::new(), |_| {
                calls += 1;
                Ok(())
            })
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "binary array",
                actual: 4,
                maximum: 3,
            }
        ));
        assert_eq!((calls, reader.position(), budget.used()), (0, 0, 0));
    }

    #[test]
    fn bounded_vector_rolls_back_the_cursor_and_charge_on_failure() {
        let budget = SharedByteBudget::new(8);
        let cancel = CancellationToken::new();
        let mut reader = BinaryReader::new(&[1, 2, 3]);
        let read = |reader: &mut BinaryReader<'_>| reader.read_u8().map(u32::from);
        for (count, maximum) in [(3, 2), (3, 3)] {
            let error = reader
                .read_vec_bounded(count, maximum, &budget, &cancel, read)
                .unwrap_err();
            assert!(matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded { .. }
            ));
        }
        reader
            .read_vec_bounded(2, 2, &budget, &cancel, |reader| {
                reader.read_u16_le().map(u32::from)
            })
            .unwrap_err();
        assert_eq!((reader.position(), budget.used()), (0, 0));
        reader
            .read_vec_bounded(1, 1, &budget, &cancel, |reader| {
                *reader = BinaryReader::new(b"other");
                read(reader)
            })
            .unwrap_err();
        assert_eq!((reader.position(), budget.used()), (0, 0));
        let values = reader
            .read_vec_bounded(2, 2, &budget, &cancel, read)
            .unwrap();
        assert_eq!(values, [1, 2]);
        assert_eq!((reader.position(), budget.used()), (2, 8));

        let budget = SharedByteBudget::new(8);
        let error = reader
            .read_vec_bounded(1, 1, &budget, &cancel, |reader| {
                cancel.cancel();
                read(reader)
            })
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        assert_eq!((reader.position(), budget.used()), (2, 0));
    }
}
