use baozi_core::{CustomAttributeData, Positions, Primitive, TexcoordChannel, TexcoordValues};
use baozi_import::util::alloc::try_reserve;
use baozi_import::util::number::{parse_f32, parse_f64};
use baozi_import::{ImportContext, ImportError, ImportMode};

use super::super::header::{Field, Property, Scalar, Shape};
use super::super::lexer::token;
use super::super::{ITEMS_PER_CHECK, poll, push, reserve_decoded, reserved};
use super::{Indices, Kind, Row};

impl Row<'_, '_> {
    fn scalar(&mut self, ctx: &ImportContext<'_>, ty: Scalar) -> Result<f64, ImportError> {
        let value = match self {
            Self::Ascii(text) => {
                let word = token(text, ctx)?
                    .ok_or_else(|| ImportError::invalid_data("missing PLY scalar"))?;
                match ty {
                    Scalar::I8 => word.parse::<i8>().ok().map(f64::from),
                    Scalar::U8 => word.parse::<u8>().ok().map(f64::from),
                    Scalar::I16 => word.parse::<i16>().ok().map(f64::from),
                    Scalar::U16 => word.parse::<u16>().ok().map(f64::from),
                    Scalar::I32 => word.parse::<i32>().ok().map(f64::from),
                    Scalar::U32 => word.parse::<u32>().ok().map(f64::from),
                    Scalar::F32 => parse_f32(word).ok().map(f64::from),
                    Scalar::F64 => parse_f64(word).ok(),
                }
                .ok_or_else(|| ImportError::invalid_data("invalid PLY scalar"))?
            }
            Self::Binary(body) => {
                let reader = &mut body.reader;
                macro_rules! read {
                    ($le:ident, $be:ident) => {
                        f64::from(if body.little {
                            reader.$le()?
                        } else {
                            reader.$be()?
                        })
                    };
                }
                match ty {
                    Scalar::I8 => f64::from(reader.read_i8()?),
                    Scalar::U8 => f64::from(reader.read_u8()?),
                    Scalar::I16 => read!(read_i16_le, read_i16_be),
                    Scalar::U16 => read!(read_u16_le, read_u16_be),
                    Scalar::I32 => read!(read_i32_le, read_i32_be),
                    Scalar::U32 => read!(read_u32_le, read_u32_be),
                    Scalar::F32 => read!(read_f32_le, read_f32_be),
                    Scalar::F64 if body.little => reader.read_f64_le()?,
                    Scalar::F64 => reader.read_f64_be()?,
                }
            }
        };
        if value.is_finite() {
            Ok(value)
        } else {
            Err(ImportError::invalid_data("non-finite PLY scalar"))
        }
    }

    fn fixed(&mut self, ctx: &ImportContext<'_>, ty: Scalar) -> Result<f64, ImportError> {
        if let Self::Binary(body) = self {
            body.fixed_remaining -= ty.width();
        }
        self.scalar(ctx, ty)
    }

    fn list(
        &mut self,
        ctx: &ImportContext<'_>,
        count: Scalar,
        item: Scalar,
    ) -> Result<usize, ImportError> {
        let count = self.fixed(ctx, count)?;
        if count < 0.0 {
            return Err(ImportError::invalid_data("negative PLY list count"));
        }
        let count = count as usize;
        let possible = match self {
            Self::Ascii(text) => text.len() / 2,
            Self::Binary(body) => (body.reader.remaining() - body.fixed_remaining) / item.width(),
        };
        if count > possible {
            return Err(ImportError::invalid_data(
                "PLY list exceeds the available payload",
            ));
        }
        Ok(count)
    }
}

pub(super) struct Record {
    xyz: [f64; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    rgba: [f32; 4],
    pub(super) color_clamped: bool,
    custom: Vec<f64>,
}

impl Record {
    pub(super) fn new(custom_attributes: usize) -> Result<Self, ImportError> {
        let mut record = Self {
            xyz: [0.0; 3],
            normal: [0.0; 3],
            uv: [0.0; 2],
            rgba: [0.0, 0.0, 0.0, 1.0],
            color_clamped: false,
            custom: reserved(custom_attributes, "PLY scalar record")?,
        };
        record.custom.resize(custom_attributes, 0.0);
        Ok(record)
    }

    pub(super) fn read(
        &mut self,
        ctx: &ImportContext<'_>,
        row: &mut Row<'_, '_>,
        properties: &[Property<'_>],
        output: &mut Primitive,
        kind: Kind,
        budget: &mut Indices,
    ) -> Result<(usize, usize), ImportError> {
        let mut face = None;
        let mut uv = None;
        let mut repetitions = 1;
        let min_face_corners = if ctx.mode() == ImportMode::Strict {
            3
        } else {
            2
        };
        self.color_clamped = false;
        for (index, property) in properties.iter().enumerate() {
            poll(ctx, index)?;
            match property.shape {
                Shape::Scalar(ty) => {
                    let value = row.fixed(ctx, ty)?;
                    match property.field {
                        Field::Xyz(lane) => self.xyz[lane] = value,
                        Field::Normal(lane) => self.normal[lane] = finite_f32(value)?,
                        Field::Uv(lane) => self.uv[lane] = finite_f32(value)?,
                        Field::Color(lane) => {
                            let value = ty.color_value(value);
                            let value = if (0.0..=1.0).contains(&value) {
                                value
                            } else {
                                if ctx.mode() == ImportMode::Strict {
                                    return Err(ImportError::invalid_data(
                                        "invalid PLY color component",
                                    ));
                                }
                                self.color_clamped = true;
                                value.clamp(0.0, 1.0)
                            };
                            self.rgba[lane] = value as f32;
                        }
                        Field::Custom(slot) => self.custom[slot] = value,
                        _ => {}
                    }
                }
                Shape::List { count, item } => {
                    let count = row.list(ctx, count, item)?;
                    match property.field {
                        Field::Indices => {
                            let indices = output.indices.get_or_insert_with(Vec::new);
                            if kind == Kind::Strip {
                                repetitions = strip(ctx, row, item, count, indices, budget)?;
                            } else {
                                if count < min_face_corners {
                                    return Err(ImportError::invalid_data(
                                        "PLY face needs at least three indices",
                                    ));
                                }
                                check_uv(Some(count), uv)?;
                                let keep = count >= 3;
                                if keep {
                                    budget.take(count)?;
                                    reserve_decoded(ctx, indices, count, "PLY face indices")?;
                                }
                                for index in 0..count {
                                    poll(ctx, index)?;
                                    let vertex = budget.vertex(row.scalar(ctx, item)?)?;
                                    if keep {
                                        indices.push(vertex);
                                    }
                                }
                                face = Some(count);
                            }
                        }
                        Field::CornerUv => {
                            let pairs = count / 2;
                            if !count.is_multiple_of(2) || pairs < min_face_corners {
                                return Err(ImportError::invalid_data(
                                    "PLY face.texcoord needs two values per corner",
                                ));
                            }
                            check_uv(face, Some(pairs))?;
                            let keep = pairs >= 3;
                            let values = channel_values(&mut output.texcoords[0]);
                            if keep {
                                if face.is_none() {
                                    budget.check(pairs)?;
                                }
                                reserve_decoded(ctx, values, pairs, "PLY corner UVs")?;
                            }
                            for index in 0..pairs {
                                poll(ctx, index)?;
                                let pair = [
                                    finite_f32(row.scalar(ctx, item)?)?,
                                    finite_f32(row.scalar(ctx, item)?)?,
                                ];
                                if keep {
                                    values.push(pair);
                                }
                            }
                            uv = Some(pairs);
                        }
                        _ => {
                            for index in 0..count {
                                poll(ctx, index)?;
                                row.scalar(ctx, item)?;
                            }
                        }
                    }
                }
            }
        }
        if let Row::Ascii(text) = row
            && token(text, ctx)?.is_some()
        {
            return Err(ImportError::invalid_data("trailing tokens in PLY record"));
        }
        Ok((face.unwrap_or(0), repetitions))
    }

    pub(super) fn emit(
        &self,
        ctx: &ImportContext<'_>,
        output: &mut Primitive,
        kind: Kind,
        repetitions: usize,
    ) -> Result<(), ImportError> {
        if kind == Kind::Vertex {
            match &mut output.positions {
                Positions::F32(values) => {
                    push(values, self.xyz.map(|value| value as f32), "PLY positions")?
                }
                Positions::F64(values) => push(values, self.xyz, "PLY positions")?,
                _ => {
                    return Err(ImportError::invalid_data(
                        "unsupported PLY position storage",
                    ));
                }
            }
            if let Some(channel) = output.texcoords.first_mut() {
                push(channel_values(channel), self.uv, "PLY vertex UVs")?;
            }
        }
        if let Some(normals) = &mut output.normals {
            repeat(ctx, &mut normals.values, self.normal, repetitions)?;
        }
        if let Some(color) = output.colors.first_mut() {
            repeat(ctx, &mut color.values, self.rgba, repetitions)?;
        }
        for (index, (attribute, &value)) in output
            .custom_attributes
            .iter_mut()
            .zip(&self.custom)
            .enumerate()
        {
            poll(ctx, index)?;
            match &mut attribute.data {
                CustomAttributeData::F32(values) => repeat(ctx, values, value as f32, repetitions)?,
                CustomAttributeData::F64(values) => repeat(ctx, values, value, repetitions)?,
                CustomAttributeData::I32(values) => repeat(ctx, values, value as i32, repetitions)?,
                CustomAttributeData::U32(values) => repeat(ctx, values, value as u32, repetitions)?,
                _ => {
                    return Err(ImportError::invalid_data(
                        "unsupported PLY custom attribute storage",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn strip(
    ctx: &ImportContext<'_>,
    row: &mut Row<'_, '_>,
    item: Scalar,
    count: usize,
    indices: &mut Vec<u32>,
    budget: &mut Indices,
) -> Result<usize, ImportError> {
    let start = indices.len();
    let mut previous = [0; 2];
    let mut segment: usize = 0;
    for index in 0..count {
        poll(ctx, index)?;
        let value = row.scalar(ctx, item)?;
        if value == -1.0 {
            check_strip_length(segment)?;
            segment = 0;
            continue;
        }
        let vertex = budget.vertex(value)?;
        if segment < 2 {
            previous[segment] = vertex;
        } else {
            budget.take(3)?;
            reserve_decoded(ctx, indices, 3, "PLY strip indices")?;
            let first = segment % 2;
            indices.extend_from_slice(&[previous[first], previous[1 - first], vertex]);
            previous = [previous[1], vertex];
        }
        segment += 1;
    }
    check_strip_length(segment)?;
    Ok((indices.len() - start) / 3)
}

fn check_strip_length(count: usize) -> Result<(), ImportError> {
    if matches!(count, 1 | 2) {
        return Err(ImportError::invalid_data(
            "PLY triangle strip needs at least three indices per segment",
        ));
    }
    Ok(())
}

fn check_uv(face: Option<usize>, uv: Option<usize>) -> Result<(), ImportError> {
    if let (Some(face), Some(uv)) = (face, uv)
        && face != uv
    {
        return Err(ImportError::invalid_data(
            "PLY face.texcoord needs two values per corner",
        ));
    }
    Ok(())
}

fn finite_f32(value: f64) -> Result<f32, ImportError> {
    let value = value as f32;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ImportError::invalid_data(
            "PLY attribute exceeds finite f32 range",
        ))
    }
}

fn channel_values(channel: &mut TexcoordChannel) -> &mut Vec<[f32; 2]> {
    let TexcoordValues::Vec2(values) = &mut channel.values else {
        unreachable!()
    };
    values
}

fn repeat<T: Copy>(
    ctx: &ImportContext<'_>,
    values: &mut Vec<T>,
    value: T,
    count: usize,
) -> Result<(), ImportError> {
    try_reserve(values, count, "PLY attribute values")?;
    let mut remaining = count;
    while remaining > 0 {
        let batch = remaining.min(ITEMS_PER_CHECK);
        if count > ITEMS_PER_CHECK {
            ctx.check_cancelled()?;
        }
        values.resize(values.len() + batch, value);
        remaining -= batch;
    }
    Ok(())
}
