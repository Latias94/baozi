use std::borrow::Cow;
use std::mem::size_of;

use baozi_import::util::alloc::try_reserve_exact;
use baozi_import::{
    ByteReservation, DecodeBudget, ImportContext, ImportError, ImportLimits,
    util::number::{parse_f64, parse_i64},
};

use crate::invalid;

pub(crate) struct Parsed<'a> {
    pub(crate) version: u32,
    pub(crate) nodes: Vec<FbxNode<'a>>,
}

#[derive(Debug)]
pub(crate) struct FbxNode<'a> {
    pub(crate) name: &'a str,
    pub(crate) properties: Vec<FbxProperty<'a>>,
    pub(crate) children: Vec<Self>,
}

#[derive(Debug)]
pub(crate) enum FbxProperty<'a> {
    Integer(i64),
    Real(f64),
    Bool(bool),
    Text(Cow<'a, str>),
    Raw(&'a [u8]),
    Array(Array<'a>),
}

#[derive(Debug)]
pub(crate) enum Array<'a> {
    Binary {
        encoding: ArrayEncoding,
        count: usize,
        bytes: Cow<'a, [u8]>,
        big_endian: bool,
    },
    Compressed {
        count: usize,
    },
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    Encoded {
        encoding: ArrayEncoding,
        count: usize,
        bytes: &'a [u8],
        big_endian: bool,
    },
    Ascii {
        count: usize,
        numbers: &'a str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayEncoding {
    Bool,
    U8,
    I32,
    I64,
    F32,
    F64,
}

impl ArrayEncoding {
    pub(crate) const fn width(self) -> usize {
        match self {
            Self::Bool | Self::U8 => 1,
            Self::I32 | Self::F32 => 4,
            Self::I64 | Self::F64 => 8,
        }
    }

    fn decode(self, bytes: &[u8], big_endian: bool) -> Result<Number, ImportError> {
        fn read<const N: usize>(bytes: &[u8], big_endian: bool) -> Result<[u8; N], ImportError> {
            let mut bytes: [u8; N] = bytes.try_into().map_err(|_| invalid("truncated array"))?;
            if big_endian {
                bytes.reverse();
            }
            Ok(bytes)
        }

        Ok(match self {
            Self::Bool => Number::Integer(i64::from(read::<1>(bytes, false)?[0] & 1)),
            Self::U8 => Number::Integer(i64::from(read::<1>(bytes, false)?[0])),
            Self::I32 => Number::Integer(i64::from(i32::from_le_bytes(read(bytes, big_endian)?))),
            Self::I64 => Number::Integer(i64::from_le_bytes(read(bytes, big_endian)?)),
            Self::F32 => Number::Real(f64::from(f32::from_le_bytes(read(bytes, big_endian)?))),
            Self::F64 => Number::Real(f64::from_le_bytes(read(bytes, big_endian)?)),
        })
    }
}

enum Number {
    Integer(i64),
    Real(f64),
}

impl Number {
    fn parse(value: &str) -> Option<Self> {
        if let Ok(value) = parse_i64(value) {
            Some(Self::Integer(value))
        } else {
            parse_f64(value).ok().map(Self::Real)
        }
    }

    fn from_property(value: &FbxProperty<'_>) -> Option<Self> {
        match value {
            FbxProperty::Integer(value) => Some(Self::Integer(*value)),
            FbxProperty::Bool(value) => Some(Self::Integer(i64::from(*value))),
            FbxProperty::Real(value) => Some(Self::Real(*value)),
            _ => None,
        }
    }

    fn integer(self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(value),
            Self::Real(_) => None,
        }
    }

    fn real(self) -> f64 {
        match self {
            Self::Integer(value) => value as f64,
            Self::Real(value) => value,
        }
    }
}

impl<'a> FbxNode<'a> {
    pub(crate) fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|node| node.name == name)
    }

    pub(crate) fn children_named<'b>(&'b self, name: &'b str) -> impl Iterator<Item = &'b Self> {
        self.children.iter().filter(move |node| node.name == name)
    }

    pub(crate) fn text(&self, index: usize) -> Option<&str> {
        match self.properties.get(index)? {
            FbxProperty::Text(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn integer(&self, index: usize) -> Option<i64> {
        Number::from_property(self.properties.get(index)?)?.integer()
    }

    pub(crate) fn number(&self, index: usize) -> Option<f64> {
        Some(Number::from_property(self.properties.get(index)?)?.real())
    }

    fn array(&self) -> Option<&Array<'a>> {
        match self.properties.as_slice() {
            [FbxProperty::Array(array)] => Some(array),
            _ => None,
        }
    }

    pub(crate) fn numeric_len(&self) -> usize {
        match self.array() {
            Some(
                Array::Ascii { count, .. }
                | Array::Binary { count, .. }
                | Array::Compressed { count, .. },
            ) => *count,
            #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
            Some(Array::Encoded { count, .. }) => *count,
            _ => self.properties.len(),
        }
    }

    pub(crate) fn floats(
        &self,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Vec<f64>, ImportError> {
        self.numbers(budget, context, |number| {
            let value = number.real();
            value.is_finite().then_some(value)
        })
    }

    pub(crate) fn integers(
        &self,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Vec<i64>, ImportError> {
        self.numbers(budget, context, Number::integer)
    }

    fn numbers<T>(
        &self,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
        convert: impl Fn(Number) -> Option<T>,
    ) -> Result<Vec<T>, ImportError> {
        context.check_cancelled()?;
        let count = self.numeric_len();
        let mut values = budget.array(count, "FBX numeric values")?;
        let mut append = |number| {
            if values.len().is_multiple_of(1024) {
                context.check_cancelled()?;
            }
            if values.len() == count {
                return Err(invalid("numeric array exceeds its declared count"));
            }
            let value = convert(number)
                .ok_or_else(|| invalid(format_args!("{} contains an invalid number", self.name)))?;
            values.push(value);
            Ok(())
        };
        match self.array() {
            Some(Array::Ascii { numbers, .. }) => {
                for token in numeric_tokens(numbers) {
                    append(
                        Number::parse(token).ok_or_else(|| invalid("invalid ASCII array value"))?,
                    )?;
                }
            }
            Some(Array::Binary {
                encoding,
                bytes,
                big_endian,
                ..
            }) => {
                let chunks = bytes.chunks_exact(encoding.width());
                if !chunks.remainder().is_empty() {
                    return Err(invalid("misaligned binary array"));
                }
                for value in chunks {
                    append(encoding.decode(value, *big_endian)?)?;
                }
            }
            Some(Array::Compressed { .. }) => {
                return Err(invalid("compressed array requires a full FBX parse"));
            }
            #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
            Some(Array::Encoded { .. }) => {
                return Err(invalid("compressed array requires a full FBX parse"));
            }
            None => {
                for value in &self.properties {
                    let number = Number::from_property(value).ok_or_else(|| {
                        invalid(format_args!("{} requires numeric values", self.name))
                    })?;
                    append(number)?;
                }
            }
        }
        if values.len() != count {
            return Err(invalid("numeric array is shorter than its declared count"));
        }
        Ok(values)
    }
}

pub(crate) fn numeric_tokens(mut numbers: &str) -> impl Iterator<Item = &str> {
    fn separator(c: char) -> bool {
        c.is_ascii_whitespace() || c == ','
    }

    std::iter::from_fn(move || {
        loop {
            numbers = numbers.trim_start_matches(separator);
            if numbers.starts_with(';') {
                numbers = numbers
                    .split_once(['\r', '\n'])
                    .map_or("", |(_, next)| next);
            } else {
                break;
            }
        }
        if numbers.is_empty() {
            return None;
        }
        let end = numbers
            .find(|c| separator(c) || c == ';')
            .unwrap_or(numbers.len());
        let (token, next) = numbers.split_at(end);
        numbers = next;
        Some(token)
    })
}

pub(crate) fn push<T>(
    values: &mut Vec<T>,
    value: T,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    reserve_one(values, context)?;
    values.push(value);
    Ok(())
}

pub(crate) fn reserve_one<T>(
    values: &mut Vec<T>,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    reserve_row(
        values,
        |bytes| context.reserve_bytes(PARSED_ROWS, bytes),
        ByteReservation::commit,
    )
}

pub(crate) const PARSED_ROWS: &str = "FBX allocated rows";

pub(crate) fn reserve_row<T, Charge>(
    values: &mut Vec<T>,
    reserve: impl FnOnce(u64) -> Result<Charge, ImportError>,
    commit: impl FnOnce(Charge),
) -> Result<(), ImportError> {
    if values.len() == values.capacity() {
        let additional = values.capacity().max(4);
        let bytes = additional
            .checked_mul(size_of::<T>())
            .ok_or_else(|| invalid("parsed element storage overflow"))?;
        let charge = reserve(bytes as u64)?;
        try_reserve_exact(values, additional, PARSED_ROWS)?;
        commit(charge);
    }
    Ok(())
}

pub(crate) fn check_depth(depth: usize, context: &ImportContext<'_>) -> Result<(), ImportError> {
    // Limit recursive parsing and destruction even when a caller raises the scene hierarchy quota.
    ImportLimits::check_count(
        "FBX element depth",
        depth,
        context.limits().max_depth.min(256),
    )
}

pub(crate) fn check_version(version: u32) -> Result<(), ImportError> {
    if (7100..7800).contains(&version) {
        Ok(())
    } else {
        Err(invalid(format_args!(
            "unsupported document version {version}"
        )))
    }
}
