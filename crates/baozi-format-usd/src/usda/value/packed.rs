use std::mem::size_of;

use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::util::number::parse_i64;
use baozi_import::{ByteReservation, ImportContext, ImportError, ImportLimits};
use half::f16;

use crate::layer::Value;

use super::{Kind, Literal, MAX_NESTING, Parser, float32, float64};

const RESOURCE: &str = "OpenUSD decoded bytes";

#[derive(Clone, Copy)]
pub(super) enum ArrayShape {
    I32,
    I64,
    F32,
    F64,
    Vec2f,
    Vec3f,
    Vec4f,
    Vec3d,
    Mat4d,
}

impl<'a> Parser<'a, '_, '_> {
    pub(super) fn packed(
        &mut self,
        shape: ArrayShape,
        literal: Literal,
        depth: usize,
    ) -> Result<Option<Value<'a>>, ImportError> {
        let start = (self.lex.clone(), self.token);
        let float = |parser: &mut Self| parser.packed_f32(literal);
        let value = match shape {
            ArrayShape::I32 => self
                .packed_rows(|parser| Ok(parser.packed_int()?.and_then(|n| i32::try_from(n).ok())))?
                .map(Value::I32Array),
            ArrayShape::I64 => self.packed_rows(Self::packed_int)?.map(Value::I64Array),
            ArrayShape::F32 => self.packed_rows(float)?.map(Value::F32Array),
            ArrayShape::F64 => self.packed_rows(Self::packed_f64)?.map(Value::F64Array),
            ArrayShape::Vec2f => self
                .packed_rows(|parser| parser.packed_tuple(depth + 1, float))?
                .map(Value::Vec2fArray),
            ArrayShape::Vec3f => self
                .packed_rows(|parser| parser.packed_tuple(depth + 1, float))?
                .map(Value::Vec3fArray),
            ArrayShape::Vec4f => self
                .packed_rows(|parser| parser.packed_tuple(depth + 1, float))?
                .map(Value::Vec4fArray),
            ArrayShape::Vec3d => self
                .packed_rows(|parser| parser.packed_tuple(depth + 1, Self::packed_f64))?
                .map(Value::Vec3dArray),
            ArrayShape::Mat4d => self
                .packed_rows(|parser| parser.packed_matrix(depth + 1))?
                .map(Value::Mat4dArray),
        };
        if value.is_none() {
            // Some semantic readers recover from mixed values and wrong row widths.
            // Replay those arrays through the generic grammar with an empty reservation.
            (self.lex, self.token) = start;
        }
        Ok(value)
    }

    fn packed_rows<T>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<Option<T>, ImportError>,
    ) -> Result<Option<Vec<T>>, ImportError> {
        let mut reservation = self.ctx.reserve_bytes(RESOURCE, 0)?;
        let mut values = Vec::new();
        while !self.eat(b']')? {
            let Some(value) = item(self)? else {
                return Ok(None);
            };
            if values.len() == values.capacity() {
                grow(&mut values, &mut reservation, self.ctx)?;
            }
            values.push(value);
            if self.eat(b']')? {
                break;
            }
            self.expect(b',')?;
        }
        values.shrink_to_fit();
        if !reservation.commit_bytes(bytes::<T>(values.capacity())?) {
            return Err(ImportError::invalid_data(
                "incomplete USDA array reservation",
            ));
        }
        Ok(Some(values))
    }

    fn packed_int(&mut self) -> Result<Option<i64>, ImportError> {
        Ok(self
            .number_text()?
            .and_then(|(_, text)| parse_i64(text).ok()))
    }

    fn packed_f32(&mut self, literal: Literal) -> Result<Option<f32>, ImportError> {
        self.number_text()?
            .map(|(token, text)| {
                let value = float32(token, text)?;
                // OpenUSD rounds half literals through float, retaining IEEE special values.
                Ok(if literal == Literal::Half {
                    f16::from_f32(value).to_f32()
                } else {
                    value
                })
            })
            .transpose()
    }

    fn packed_f64(&mut self) -> Result<Option<f64>, ImportError> {
        self.number_text()?
            .map(|(token, text)| float64(token, text))
            .transpose()
    }

    fn packed_tuple<T: Copy + Default, const N: usize>(
        &mut self,
        depth: usize,
        mut item: impl FnMut(&mut Self) -> Result<Option<T>, ImportError>,
    ) -> Result<Option<[T; N]>, ImportError> {
        if self.token.kind != Kind::Punct(b'(') {
            return Ok(None);
        }
        ImportLimits::check_count("USDA value nesting", depth, MAX_NESTING)?;
        self.advance()?;
        let mut tuple = [T::default(); N];
        for (index, out) in tuple.iter_mut().enumerate() {
            if index != 0 {
                if self.eat(b')')? {
                    return Ok(None);
                }
                self.expect(b',')?;
            }
            let Some(value) = item(self)? else {
                return Ok(None);
            };
            *out = value;
        }
        if self.eat(b')')? {
            return Ok(Some(tuple));
        }
        self.expect(b',')?;
        Ok(self.eat(b')')?.then_some(tuple))
    }

    fn packed_matrix(&mut self, depth: usize) -> Result<Option<[f64; 16]>, ImportError> {
        let Some(rows) = self.packed_tuple::<[f64; 4], 4>(depth, |parser| {
            parser.packed_tuple(depth + 1, Self::packed_f64)
        })?
        else {
            return Ok(None);
        };
        let mut matrix = [0.0; 16];
        for (out, value) in matrix.iter_mut().zip(rows.into_iter().flatten()) {
            *out = value;
        }
        Ok(Some(matrix))
    }
}

fn grow<T>(
    values: &mut Vec<T>,
    reservation: &mut ByteReservation,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let available = ctx
        .limits()
        .max_total_bytes
        .saturating_sub(ctx.budget().used());
    let room = usize::try_from(available / (size_of::<T>() as u64).max(1)).unwrap_or(usize::MAX);
    let growth = values.capacity().max(4).min(room).max(1);
    let capacity = values
        .capacity()
        .checked_add(growth)
        .ok_or_else(|| ImportError::invalid_data("USDA packed array capacity overflows"))?;
    reservation.reserve_more(RESOURCE, bytes::<T>(growth)?)?;
    try_reserve_exact(values, growth, RESOURCE)?;
    let excess = values.capacity().saturating_sub(capacity);
    if excess != 0 {
        reservation.reserve_more(RESOURCE, bytes::<T>(excess)?)?;
    }
    Ok(())
}

fn bytes<T>(count: usize) -> Result<u64, ImportError> {
    (count as u64)
        .checked_mul(size_of::<T>() as u64)
        .ok_or_else(|| ImportError::invalid_data("USDA packed array size overflows"))
}
