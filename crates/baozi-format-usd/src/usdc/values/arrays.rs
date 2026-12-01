use std::mem::size_of;

use baozi_import::ImportError;
use baozi_import::util::alloc::try_reserve_exact;

use crate::{
    layer::Value,
    usdc::{Reader, checkpoint, compression::integers, invalid, size},
};

use super::{Number, Rep, Shape, Values, half, read_double, read_float};

const MIN_COMPRESSED_ARRAY: usize = 16;

impl<'a> Values<'_, 'a, '_> {
    pub(super) fn array(&self, rep: Rep, shape: Option<Shape>) -> Result<Value<'a>, ImportError> {
        if rep.payload() == 0 {
            return Ok(Value::Array(Vec::new()));
        }
        let mut reader = self.tables.value_reader(rep.payload())?;
        let Some(shape) = shape else {
            return self.indexed_array(&mut reader, rep.kind());
        };
        let count = reader.count()?;
        if rep.is_compressed() && count >= MIN_COMPRESSED_ARRAY {
            self.compressed_array(&mut reader, shape, count)
        } else {
            self.raw_elements(&mut reader, shape, count)
        }
    }

    pub(super) fn raw_array(
        &self,
        reader: &mut Reader<'_>,
        shape: Shape,
    ) -> Result<Value<'a>, ImportError> {
        let count = reader.count()?;
        self.raw_elements(reader, shape, count)
    }

    fn raw_elements(
        &self,
        reader: &mut Reader<'_>,
        shape: Shape,
        count: usize,
    ) -> Result<Value<'a>, ImportError> {
        use Number::{Double, Float, Half, Int, Long};
        use Shape::{Matrix, Quaternion, Scalar, Vector};

        let mut rows = Reader::new(reader.take(size(count, shape.width())?)?);
        match shape {
            Scalar(Int) => self
                .read_rows(&mut rows, count, |row| Ok(row.u32()? as i32))
                .map(Value::I32Array),
            Scalar(Long) => self
                .read_rows(&mut rows, count, |row| Ok(row.u64()? as i64))
                .map(Value::I64Array),
            Scalar(Half) => self
                .read_rows(&mut rows, count, read_half)
                .map(Value::F32Array),
            Scalar(Float) => self
                .read_rows(&mut rows, count, read_float)
                .map(Value::F32Array),
            Scalar(Double) => self
                .read_rows(&mut rows, count, read_double)
                .map(Value::F64Array),
            Vector(Float, lanes) => self.float_vectors(&mut rows, count, lanes, read_float),
            Vector(Half, lanes) => self.float_vectors(&mut rows, count, lanes, read_half),
            Quaternion(Float) => self
                .read_rows(&mut rows, count, |row| quaternion(row, read_float))
                .map(Value::Vec4fArray),
            Quaternion(Half) => self
                .read_rows(&mut rows, count, |row| quaternion(row, read_half))
                .map(Value::Vec4fArray),
            Vector(Double, 3) => self
                .read_rows(&mut rows, count, |row| components(row, read_double))
                .map(Value::Vec3dArray),
            Matrix(4) => self
                .read_rows(&mut rows, count, |row| components(row, read_double))
                .map(Value::Mat4dArray),
            _ => self
                .read_rows(&mut rows, count, |row| self.element(shape, row))
                .map(Value::Array),
        }
    }

    fn float_vectors(
        &self,
        rows: &mut Reader<'_>,
        count: usize,
        lanes: usize,
        read: impl Fn(&mut Reader<'_>) -> Result<f32, ImportError>,
    ) -> Result<Value<'a>, ImportError> {
        match lanes {
            2 => self
                .read_rows(rows, count, |row| components(row, &read))
                .map(Value::Vec2fArray),
            3 => self
                .read_rows(rows, count, |row| components(row, &read))
                .map(Value::Vec3fArray),
            4 => self
                .read_rows(rows, count, |row| components(row, &read))
                .map(Value::Vec4fArray),
            _ => Err(invalid("invalid USDC vector width")),
        }
    }

    fn compressed_array(
        &self,
        reader: &mut Reader<'_>,
        shape: Shape,
        count: usize,
    ) -> Result<Value<'a>, ImportError> {
        let Shape::Scalar(number) = shape else {
            return Err(invalid("USDC compound array cannot be compressed"));
        };
        match number {
            Number::Int | Number::UInt => {
                let decoded = integers::<u32>(reader, count, self.ctx)?;
                let rows = decoded.rows.iter().copied();
                if number == Number::Int {
                    self.map_rows(rows, |n| Ok(n as i32)).map(Value::I32Array)
                } else {
                    self.map_rows(rows, |n| Ok(Value::Unsigned(u64::from(n))))
                        .map(Value::Array)
                }
            }
            Number::Long | Number::ULong => {
                let decoded = integers::<u64>(reader, count, self.ctx)?;
                let rows = decoded.rows.iter().copied();
                if number == Number::Long {
                    self.map_rows(rows, |n| Ok(n as i64)).map(Value::I64Array)
                } else {
                    self.map_rows(rows, |n| Ok(Value::Unsigned(n)))
                        .map(Value::Array)
                }
            }
            Number::Half | Number::Float | Number::Double => match reader.u8()? {
                b'i' => {
                    let decoded = integers::<u32>(reader, count, self.ctx)?;
                    let rows = decoded.rows.iter().map(|&bits| bits as i32);
                    if number == Number::Float {
                        self.map_rows(rows, |n| Ok(n as f32)).map(Value::F32Array)
                    } else {
                        // Integer-compressed half has historically widened every i32 exactly.
                        self.map_rows(rows, |n| Ok(f64::from(n)))
                            .map(Value::F64Array)
                    }
                }
                b't' => self.float_palette(reader, count, number),
                _ => Err(invalid("invalid USDC float compression code")),
            },
            _ => Err(invalid("unsupported USDC compressed array type")),
        }
    }

    fn float_palette(
        &self,
        reader: &mut Reader<'_>,
        count: usize,
        number: Number,
    ) -> Result<Value<'a>, ImportError> {
        let width = number.width();
        let palette_count = reader.u32()? as usize;
        let palette = reader.take(size(palette_count, width)?)?;
        let decoded = integers::<u32>(reader, count, self.ctx)?;
        let indices = decoded.rows.iter().copied();
        let entry = |index: u32| {
            let index = index as usize;
            if index >= palette_count {
                return Err(invalid("USDC float palette index out of bounds"));
            }
            Ok(Reader::new(&palette[index * width..]))
        };
        match number {
            Number::Half => self
                .map_rows(indices, |index| read_half(&mut entry(index)?))
                .map(Value::F32Array),
            Number::Float => self
                .map_rows(indices, |index| read_float(&mut entry(index)?))
                .map(Value::F32Array),
            Number::Double => self
                .map_rows(indices, |index| read_double(&mut entry(index)?))
                .map(Value::F64Array),
            _ => Err(invalid("unsupported USDC float palette type")),
        }
    }

    fn read_rows<T>(
        &self,
        rows: &mut Reader<'_>,
        count: usize,
        mut read: impl FnMut(&mut Reader<'_>) -> Result<T, ImportError>,
    ) -> Result<Vec<T>, ImportError> {
        self.map_rows(0..count, |_| read(rows))
    }

    fn map_rows<T, R>(
        &self,
        rows: impl ExactSizeIterator<Item = R>,
        mut map: impl FnMut(R) -> Result<T, ImportError>,
    ) -> Result<Vec<T>, ImportError> {
        let count = rows.len();
        let reservation = self
            .ctx
            .reserve_bytes("OpenUSD decoded bytes", size(count, size_of::<T>())? as u64)?;
        let mut output = Vec::new();
        try_reserve_exact(&mut output, count, "USDC array values")?;
        for (i, row) in rows.enumerate() {
            checkpoint(self.ctx, i)?;
            output.push(map(row)?);
        }
        reservation.commit();
        Ok(output)
    }
}

fn read_half(reader: &mut Reader<'_>) -> Result<f32, ImportError> {
    Ok(half(reader.u16()?) as f32)
}

fn components<T: Copy + Default, const N: usize>(
    reader: &mut Reader<'_>,
    mut read: impl FnMut(&mut Reader<'_>) -> Result<T, ImportError>,
) -> Result<[T; N], ImportError> {
    let mut components = [T::default(); N];
    for lane in &mut components {
        *lane = read(reader)?;
    }
    Ok(components)
}

fn quaternion(
    reader: &mut Reader<'_>,
    read: impl FnMut(&mut Reader<'_>) -> Result<f32, ImportError>,
) -> Result<[f32; 4], ImportError> {
    let [x, y, z, real] = components(reader, read)?;
    Ok([real, x, y, z])
}
