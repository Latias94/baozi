//! Crate `ValueRep` tags and the payloads they reference.
//!
//! Type and flag bits sit above a 48-bit payload containing inline bits, a table
//! index, or an absolute file offset. Out-of-line values are placed on eight-byte boundaries.

use baozi_export::{ExportContext, ExportError};

use super::super::layer::Value;
use super::tables::Tables;
use super::{BOOTSTRAP_SIZE, Output, advance, checkpoint, invalid, reserve};

const ARRAY: u64 = 1 << 63;
const INLINE: u64 = 1 << 62;
const END_OF_VALUE_AREA: u64 = 1 << 48;

const BOOL: u8 = 1;
const INT: u8 = 3;
const FLOAT: u8 = 8;
const DOUBLE: u8 = 9;
const STRING: u8 = 10;
pub(super) const TOKEN: u8 = 11;
const ASSET: u8 = 12;
const MATRIX4D: u8 = 15;
const QUATD: u8 = 16;
const QUATF: u8 = 17;
const VEC2F: u8 = 20;
const VEC3D: u8 = 23;
const VEC3F: u8 = 24;
const VEC3H: u8 = 25;
const VEC4F: u8 = 28;
const TOKEN_LIST: u8 = 32;
const PATH_LIST: u8 = 34;
const TOKEN_VECTOR: u8 = 41;
pub(super) const SPECIFIER: u8 = 42;
pub(super) const VARIABILITY: u8 = 44;
const TIME_SAMPLES: u8 = 46;
const DOUBLE_VECTOR: u8 = 48;

const PREPENDED_ITEMS: u8 = 1 << 5;
const EXPLICIT: u8 = 1;
const EXPLICIT_ITEMS: u8 = 1 << 1;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) struct Rep(pub(super) u64);

impl Rep {
    pub(super) fn inline(kind: u8, value: u32) -> Self {
        Self(INLINE | (u64::from(kind) << 48) | u64::from(value))
    }

    fn at(kind: u8, array: bool, offset: u64) -> Self {
        Self((if array { ARRAY } else { 0 }) | (u64::from(kind) << 48) | offset)
    }
}

pub(super) struct Body<'a> {
    end: u64,
    segments: Vec<Segment<'a>>,
}

struct Segment<'a> {
    offset: u64,
    end: u64,
    payload: Payload<'a>,
}

enum Payload<'a> {
    Numeric(&'a Value),
    Indices(Vec<u32>, Option<u8>),
    Times(&'a [(f64, Value)]),
    Samples { times: Rep, values: Vec<Rep> },
}

impl<'a> Body<'a> {
    pub(super) fn new() -> Self {
        Self {
            end: BOOTSTRAP_SIZE,
            segments: Vec::new(),
        }
    }

    pub(super) fn end(&self) -> u64 {
        self.end
    }

    pub(super) fn write(self, output: &mut Output<'_, '_>) -> Result<(), ExportError> {
        for segment in self.segments {
            output.align()?;
            output.at(segment.offset)?;
            segment.payload.write(output)?;
            output.at(segment.end)?;
        }
        output.at(self.end)
    }

    pub(super) fn value(
        &mut self,
        value: &'a Value,
        tables: &mut Tables<'a>,
        ctx: &ExportContext<'_>,
    ) -> Result<Rep, ExportError> {
        match value {
            Value::Bool(flag) => Ok(Rep::inline(BOOL, u32::from(*flag))),
            Value::Int(number) => Ok(Rep::inline(INT, *number as u32)),
            Value::Float(number) => Ok(Rep::inline(FLOAT, number.to_bits())),
            Value::FloatWithPreciseLiteral(number) => {
                Ok(Rep::inline(FLOAT, (*number as f32).to_bits()))
            }
            Value::String(text) => Ok(Rep::inline(STRING, tables.string(text, ctx)?)),
            Value::Token(text) => Ok(Rep::inline(TOKEN, tables.token(text, ctx)?)),
            Value::Asset(path) => Ok(Rep::inline(ASSET, tables.token(path, ctx)?)),
            Value::Tokens(tokens) | Value::PrependedTokens(tokens) => {
                let mut indices = Vec::new();
                reserve(&mut indices, tokens.len())?;
                for (row, token) in tokens.iter().enumerate() {
                    checkpoint(ctx, row)?;
                    indices.push(tables.token(token, ctx)?);
                }
                if matches!(value, Value::Tokens(_)) {
                    self.indices(TOKEN, true, indices, None)
                } else {
                    self.indices(
                        TOKEN_LIST,
                        false,
                        indices,
                        Some(if tokens.is_empty() {
                            0
                        } else {
                            PREPENDED_ITEMS
                        }),
                    )
                }
            }
            Value::Double(_) => self.scalar(DOUBLE, 8, value),
            Value::Vec2(_) => self.scalar(VEC2F, 8, value),
            Value::Vec3(_) => self.scalar(VEC3F, 12, value),
            Value::Vec3d(_) => self.scalar(VEC3D, 24, value),
            Value::Vec4(_) => self.scalar(VEC4F, 16, value),
            Value::Quat(_) => self.scalar(QUATF, 16, value),
            Value::Quatd(_) => self.scalar(QUATD, 32, value),
            Value::Matrix(_) => self.scalar(MATRIX4D, 128, value),
            Value::Ints(values) => self.array(INT, values.len(), 4, value),
            Value::Floats(values) => self.array(FLOAT, values.len(), 4, value),
            Value::Vec2s(values) => self.array(VEC2F, values.len(), 8, value),
            Value::Vec3s(values) => self.array(VEC3F, values.len(), 12, value),
            Value::Vec4s(values) => self.array(VEC4F, values.len(), 16, value),
            Value::Quats(values) => self.array(QUATF, values.len(), 16, value),
            Value::Half3s(values) => self.array(VEC3H, values.len(), 6, value),
            Value::Matrices(values) => self.array(MATRIX4D, values.len(), 128, value),
        }
    }

    pub(super) fn attribute(
        &mut self,
        value: &'a Value,
        type_name: &str,
        tables: &mut Tables<'a>,
        ctx: &ExportContext<'_>,
    ) -> Result<Rep, ExportError> {
        let rep = self.value(value, tables, ctx)?;
        let base = type_name.strip_suffix("[]");
        let kind = match base.unwrap_or(type_name) {
            "bool" => BOOL,
            "int" => INT,
            "float" => FLOAT,
            "double" => DOUBLE,
            "string" => STRING,
            "token" => TOKEN,
            "asset" => ASSET,
            "matrix4d" | "frame4d" => MATRIX4D,
            "quatf" => QUATF,
            "quatd" => QUATD,
            "float2" | "texCoord2f" => VEC2F,
            "float3" | "point3f" | "vector3f" | "normal3f" | "color3f" | "texCoord3f" => VEC3F,
            "double3" => VEC3D,
            "half3" | "point3h" | "vector3h" | "normal3h" | "color3h" | "texCoord3h" => VEC3H,
            "float4" | "color4f" => VEC4F,
            _ => return Err(invalid("unsupported USDC declared attribute type")),
        };
        if (rep.0 >> 48) as u8 != kind || (rep.0 & ARRAY != 0) != base.is_some() {
            return Err(invalid(
                "USDC attribute value disagrees with its declared type",
            ));
        }
        Ok(rep)
    }

    pub(super) fn samples(
        &mut self,
        samples: &'a [(f64, Value)],
        type_name: &str,
        tables: &mut Tables<'a>,
        ctx: &ExportContext<'_>,
    ) -> Result<Rep, ExportError> {
        let mut values = Vec::new();
        reserve(&mut values, samples.len())?;
        let mut previous = f64::NEG_INFINITY;
        for (index, (time, value)) in samples.iter().enumerate() {
            checkpoint(ctx, index)?;
            if !time.is_finite() || *time <= previous {
                return Err(invalid(
                    "USDC time codes must be finite and strictly increasing",
                ));
            }
            previous = *time;
            values.push(self.attribute(value, type_name, tables, ctx)?);
        }
        // Lay out nested values and times first so the sample record can reference their offsets.
        let times = self.push(
            DOUBLE_VECTOR,
            false,
            extent(samples.len(), 8, 8)?,
            Payload::Times(samples),
        )?;
        self.push(
            TIME_SAMPLES,
            false,
            extent(values.len(), 8, 32)?,
            Payload::Samples { times, values },
        )
    }

    pub(super) fn children(&mut self, indices: Vec<u32>) -> Result<Rep, ExportError> {
        self.indices(TOKEN_VECTOR, false, indices, None)
    }

    pub(super) fn targets(&mut self, indices: Vec<u32>) -> Result<Rep, ExportError> {
        let header = if indices.is_empty() {
            EXPLICIT
        } else {
            EXPLICIT | EXPLICIT_ITEMS
        };
        self.indices(PATH_LIST, false, indices, Some(header))
    }

    fn scalar(&mut self, kind: u8, width: u64, value: &'a Value) -> Result<Rep, ExportError> {
        self.push(kind, false, width, Payload::Numeric(value))
    }

    fn array(
        &mut self,
        kind: u8,
        count: usize,
        width: u64,
        value: &'a Value,
    ) -> Result<Rep, ExportError> {
        // A zero array payload is Crate's empty-array sentinel.
        if count == 0 {
            return Ok(Rep::at(kind, true, 0));
        }
        self.push(
            kind,
            true,
            extent(count, width, 8)?,
            Payload::Numeric(value),
        )
    }

    fn indices(
        &mut self,
        kind: u8,
        array: bool,
        indices: Vec<u32>,
        header: Option<u8>,
    ) -> Result<Rep, ExportError> {
        if array && indices.is_empty() {
            return Ok(Rep::at(kind, true, 0));
        }
        let size = if header.is_some() && indices.is_empty() {
            1
        } else {
            extent(indices.len(), 4, 8 + u64::from(header.is_some()))?
        };
        self.push(kind, array, size, Payload::Indices(indices, header))
    }

    fn push(
        &mut self,
        kind: u8,
        array: bool,
        size: u64,
        payload: Payload<'a>,
    ) -> Result<Rep, ExportError> {
        let offset = advance(self.end, self.end.wrapping_neg() & 7)?;
        let end = advance(offset, size)?;
        // The exclusive end may equal 2^48. Every occupied byte still fits the offset field.
        if end > END_OF_VALUE_AREA {
            return Err(invalid("USDC value area exceeds the 48-bit offset range"));
        }
        reserve(&mut self.segments, 1)?;
        self.segments.push(Segment {
            offset,
            end,
            payload,
        });
        self.end = end;
        Ok(Rep::at(kind, array, offset))
    }
}

impl Payload<'_> {
    fn write(self, output: &mut Output<'_, '_>) -> Result<(), ExportError> {
        match self {
            Self::Numeric(value) => numeric(value, output),
            Self::Indices(indices, header) => {
                if let Some(header) = header {
                    output.bytes(&[header])?;
                    if indices.is_empty() {
                        return Ok(());
                    }
                }
                output.word(indices.len() as u64)?;
                output.words(indices.into_iter().map(u32::to_le_bytes))
            }
            Self::Times(samples) => {
                output.word(samples.len() as u64)?;
                output.words(samples.iter().map(|(time, _)| time.to_le_bytes()))
            }
            Self::Samples { times, values } => {
                // Each eight-byte jump skips itself because nested payloads were placed earlier.
                output.word(8)?;
                output.word(times.0)?;
                output.word(8)?;
                output.word(values.len() as u64)?;
                output.words(values.into_iter().map(|rep| rep.0.to_le_bytes()))
            }
        }
    }
}

fn numeric(value: &Value, output: &mut Output<'_, '_>) -> Result<(), ExportError> {
    // USD tuples put the real component first. The Crate quaternion payload puts it last.
    fn quaternion([real, x, y, z]: [f32; 4]) -> [f32; 4] {
        [x, y, z, real]
    }

    fn vector_array<const N: usize>(
        values: &[[f32; N]],
        output: &mut Output<'_, '_>,
    ) -> Result<(), ExportError> {
        output.word(values.len() as u64)?;
        output.words(values.iter().flatten().map(|lane| lane.to_le_bytes()))
    }

    match value {
        Value::Double(number) => output.bytes(&number.to_le_bytes()),
        Value::Vec2(tuple) => output.words(tuple.iter().map(|lane| lane.to_le_bytes())),
        Value::Vec3(tuple) => output.words(tuple.iter().map(|lane| lane.to_le_bytes())),
        Value::Vec3d(tuple) => output.words(tuple.iter().map(|lane| lane.to_le_bytes())),
        Value::Vec4(tuple) => output.words(tuple.iter().map(|lane| lane.to_le_bytes())),
        Value::Quat(tuple) => output.words(quaternion(*tuple).map(f32::to_le_bytes)),
        Value::Quatd([w, x, y, z]) => output.words([x, y, z, w].map(|lane| lane.to_le_bytes())),
        Value::Matrix(tuple) => output.words(tuple.iter().map(|lane| lane.to_le_bytes())),
        Value::Ints(values) => {
            output.word(values.len() as u64)?;
            output.words(values.iter().map(|lane| lane.to_le_bytes()))
        }
        Value::Floats(values) => {
            output.word(values.len() as u64)?;
            output.words(values.iter().map(|lane| lane.to_le_bytes()))
        }
        Value::Vec2s(values) => vector_array(values, output),
        Value::Vec3s(values) => vector_array(values, output),
        Value::Vec4s(values) => vector_array(values, output),
        Value::Quats(values) => {
            output.word(values.len() as u64)?;
            output.words(
                values
                    .iter()
                    .copied()
                    .flat_map(quaternion)
                    .map(f32::to_le_bytes),
            )
        }
        Value::Half3s(values) => {
            output.word(values.len() as u64)?;
            output.words(values.iter().flatten().map(|lane| lane.to_le_bytes()))
        }
        Value::Matrices(values) => {
            output.word(values.len() as u64)?;
            output.words(values.iter().flatten().map(|lane| lane.to_le_bytes()))
        }
        _ => Err(invalid("USDC numeric payload has a nonnumeric value")),
    }
}

fn extent(count: usize, width: u64, prefix: u64) -> Result<u64, ExportError> {
    (count as u64)
        .checked_mul(width)
        .and_then(|bytes| bytes.checked_add(prefix))
        .ok_or_else(|| invalid("USDC payload length overflow"))
}
