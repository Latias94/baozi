use std::{cmp::Ordering, collections::BinaryHeap, mem::size_of, str};

use baozi_import::util::number::{parse_f64, parse_i64, parse_u64};
use baozi_import::{ImportContext, ImportError, ImportLimits};
use half::f16;

use crate::layer::{Reference, Value, push};

use super::lexer::{Kind, Token};
use super::{MAX_NESTING, Parser};

mod packed;

use packed::ArrayShape;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Literal {
    Generic,
    Boolean,
    U8,
    U32,
    U64,
    Half,
    Float,
    Double,
}

#[derive(Clone, Copy)]
pub(super) struct ValueShape {
    literal: Literal,
    array: Option<ArrayShape>,
}

impl ValueShape {
    pub(super) const GENERIC: Self = Self::scalar(Literal::Generic);
    pub(super) const BOOLEAN: Self = Self::scalar(Literal::Boolean);

    const fn scalar(literal: Literal) -> Self {
        Self {
            literal,
            array: None,
        }
    }

    pub(super) fn for_type(name: &str) -> Self {
        let array = name.strip_suffix("[]");
        Self::declared(array.unwrap_or(name), array.is_some())
    }

    fn declared(base: &str, is_array: bool) -> Self {
        use ArrayShape::{F32, F64, I32, I64, Mat4d, Vec2f, Vec3d, Vec3f, Vec4f};
        use Literal::{Boolean, Double, Float, Generic, Half, U8, U32, U64};

        let (literal, array) = match base {
            "bool" => (Boolean, None),
            "uchar" => (U8, None),
            "uint" => (U32, None),
            "uint64" => (U64, None),
            "int" => (Generic, Some(I32)),
            "int64" => (Generic, Some(I64)),
            "half" => (Half, Some(F32)),
            "half2" | "texCoord2h" | "Vec2h" => (Half, Some(Vec2f)),
            "half3" | "texCoord3h" | "point3h" | "vector3h" | "normal3h" | "color3h" | "Vec3h" => {
                (Half, Some(Vec3f))
            }
            "half4" | "quath" | "color4h" | "Vec4h" | "Quath" => (Half, Some(Vec4f)),
            "float" => (Float, Some(F32)),
            "float2" | "texCoord2f" | "Vec2f" => (Float, Some(Vec2f)),
            "float3" | "texCoord3f" | "point3f" | "vector3f" | "normal3f" | "color3f" | "Vec3f"
            | "PointFloat" | "NormalFloat" | "VectorFloat" | "ColorFloat" => (Float, Some(Vec3f)),
            "float4" | "quatf" | "color4f" | "Vec4f" | "Quatf" => (Float, Some(Vec4f)),
            "double" | "timecode" => (Double, Some(F64)),
            "double3" | "texCoord3d" | "point3d" | "vector3d" | "normal3d" | "color3d"
            | "Vec3d" | "Point" | "Normal" | "Vector" | "Color" => (Double, Some(Vec3d)),
            "matrix4d" | "frame4d" | "Matrix4d" | "Frame" | "Transform" => (Double, Some(Mat4d)),
            "double2" | "double4" | "quatd" | "texCoord2d" | "color4d" | "matrix2d"
            | "matrix3d" | "Vec2d" | "Vec4d" | "Quatd" | "Matrix2d" | "Matrix3d" => (Double, None),
            _ => (Generic, None),
        };
        Self {
            literal,
            array: if is_array { array } else { None },
        }
    }
}

impl<'a> Parser<'a, '_, '_> {
    pub(super) fn value(
        &mut self,
        shape: ValueShape,
        depth: usize,
    ) -> Result<Value<'a>, ImportError> {
        let literal = shape.literal;
        match self.token.kind {
            Kind::Punct(open @ (b'[' | b'(' | b'{')) => {
                let depth = depth + 1;
                ImportLimits::check_count("USDA value nesting", depth, MAX_NESTING)?;
                self.advance()?;
                match open {
                    b'[' => {
                        if let Some(array) = shape.array
                            && let Some(value) = self.packed(array, literal, depth)?
                        {
                            return Ok(value);
                        }
                        self.list(b']', |parser| {
                            parser.value(ValueShape::scalar(literal), depth)
                        })
                        .map(Value::Array)
                    }
                    b'(' => {
                        if self.token.kind == Kind::Punct(b')') {
                            return Err(self
                                .token
                                .invalid("USDA tuples require at least one item"));
                        }
                        self.list(b')', |parser| {
                            parser.value(ValueShape::scalar(literal), depth)
                        })
                        .map(Value::Tuple)
                    }
                    _ => self.dictionary(depth),
                }
            }
            Kind::Word if self.is_word(b"None") => {
                self.advance()?;
                Ok(Value::None)
            }
            Kind::Word if self.is_word(b"edit") || self.is_word(b"AnimationBlock") => Err(self
                .token
                .invalid("USDA array edits and AnimationBlock are unsupported")),
            Kind::Number | Kind::Word | Kind::String(_) if literal == Literal::Boolean => {
                let token = self.advance()?;
                let val = self.lex.text(token)?;
                parse_bool(&val)
                    .map(Value::Bool)
                    .ok_or_else(|| token.invalid("invalid USDA boolean"))
            }
            Kind::Number => self.numeric(literal),
            Kind::Word => match self.lex.raw(self.token) {
                b"true" | b"false" => {
                    let is_true = self.is_word(b"true");
                    self.advance()?;
                    Ok(Value::Bool(is_true))
                }
                b"inf" | b"nan" => self.numeric(literal),
                _ => {
                    let token = self.advance()?;
                    self.lex.text(token).map(Value::Text)
                }
            },
            Kind::String(_) => self.string().map(Value::Text),
            Kind::Asset(_) => {
                let token = self.advance()?;
                self.lex.text(token).map(Value::Asset)
            }
            Kind::Path => self.path_value(),
            _ => Err(self.token.invalid("expected a USDA value")),
        }
    }

    fn numeric(&mut self, literal: Literal) -> Result<Value<'a>, ImportError> {
        let Some((token, text)) = self.number_text()? else {
            return Err(self.token.invalid("expected a USDA number"));
        };
        let unsigned = match literal {
            Literal::U8 => Some(text.parse::<u8>().map(u64::from)),
            Literal::U32 => Some(text.parse::<u32>().map(u64::from)),
            Literal::U64 => Some(parse_u64(text)),
            _ => None,
        };
        if let Some(unsigned) = unsigned {
            return unsigned
                .map(Value::Unsigned)
                .map_err(|_| token.invalid("USDA integer is outside the declared unsigned range"));
        }
        if literal == Literal::Generic {
            if let Ok(value) = parse_i64(text) {
                return Ok(Value::Integer(value));
            }
            if text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-')
            {
                return Err(token.invalid("USDA integer is outside the signed 64-bit layer range"));
            }
        }
        let number = match literal {
            Literal::Half => f16::from_f32(float32(token, text)?).to_f64(),
            Literal::Float => f64::from(float32(token, text)?),
            _ => float64(token, text)?,
        };
        Ok(Value::Float(number))
    }

    fn number_text(&mut self) -> Result<Option<(Token, &'a str)>, ImportError> {
        if self.token.kind != Kind::Number && !self.is_word(b"inf") && !self.is_word(b"nan") {
            return Ok(None);
        }
        let token = self.advance()?;
        let text = str::from_utf8(self.lex.raw(token))
            .map_err(|_| token.invalid("invalid USDA number"))?;
        Ok(Some((token, text)))
    }

    fn dictionary(&mut self, depth: usize) -> Result<Value<'a>, ImportError> {
        let mut entries = Vec::new();
        while !self.eat(b'}')? {
            let base = self.word()?;
            let type_name = self.lex.text(base)?;
            let is_array = self.eat(b'[')?;
            if is_array {
                self.expect(b']')?;
            }
            let key = if matches!(self.token.kind, Kind::String(_)) {
                self.string()?
            } else {
                let key = self.word()?;
                self.lex.text(key)?
            };
            self.expect(b'=')?;
            let val = self.value(ValueShape::declared(&type_name, is_array), depth)?;
            push(&mut entries, (Value::Text(key), val), self.budget)?;
            self.statement_end(Some(b'}'))?;
        }
        Ok(Value::Dictionary(entries))
    }

    pub(super) fn mapping(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<Value<'a>, ImportError>,
    ) -> Result<Value<'a>, ImportError> {
        self.expect(b'{')?;
        self.list(b'}', |parser| {
            let key = item(parser)?;
            parser.expect(b':')?;
            let val = item(parser)?;
            Ok((key, val))
        })
        .map(Value::Dictionary)
    }

    pub(super) fn samples(&mut self, shape: ValueShape) -> Result<Value<'a>, ImportError> {
        self.expect(b'{')?;
        let mut previous = f64::NEG_INFINITY;
        let mut ordered = true;
        let mut samples = self.list(b'}', |parser| {
            let token = parser.token;
            let key = parser.numeric(Literal::Double)?;
            let time = finite_number(&key, token)?;
            ordered &= previous < time;
            previous = time;
            parser.expect(b':')?;
            let val = parser.value(shape, 1)?;
            Ok((key, val))
        })?;
        if !ordered {
            order_samples(&mut samples, self.ctx)?;
        }
        Ok(Value::Dictionary(samples))
    }

    pub(super) fn path_value(&mut self) -> Result<Value<'a>, ImportError> {
        if self.token.kind != Kind::Path {
            return Err(self.token.invalid("expected a USDA angle-bracket path"));
        }
        let token = self.advance()?;
        self.lex.text(token).map(Value::Path)
    }

    pub(super) fn paths(&mut self) -> Result<Value<'a>, ImportError> {
        if self.eat(b'[')? {
            self.list(b']', Self::path_value).map(Value::Array)
        } else if self.is_word(b"None") {
            self.advance()?;
            Ok(Value::None)
        } else {
            self.path_value()
        }
    }

    pub(super) fn arcs(&mut self, sublayers: bool) -> Result<Value<'a>, ImportError> {
        if self.eat(b'[')? {
            self.list(b']', |parser| parser.arc(sublayers))
                .map(Value::Array)
        } else if sublayers {
            Err(self.token.invalid("expected a USDA sublayer array"))
        } else if self.is_word(b"None") {
            self.advance()?;
            Ok(Value::None)
        } else {
            self.arc(false)
        }
    }

    fn arc(&mut self, sublayer: bool) -> Result<Value<'a>, ImportError> {
        let asset = if matches!(self.token.kind, Kind::Asset(_)) {
            let token = self.advance()?;
            let asset = self.lex.text(token)?;
            if asset.is_empty() {
                return Err(token.invalid("USDA composition arc has an empty asset path"));
            }
            Some(asset)
        } else {
            None
        };
        let target = if !sublayer && self.token.kind == Kind::Path {
            let token = self.advance()?;
            let path = self.lex.text(token)?;
            // An empty external target selects the referenced layer's default prim.
            if asset.is_some() && path.is_empty() {
                None
            } else {
                Some(path)
            }
        } else {
            None
        };
        if asset.is_none() && target.is_none() {
            return Err(self.token.invalid("expected a USDA composition arc"));
        }
        let mut offset = None;
        let mut scale = None;
        if self.eat(b'(')? {
            while !self.eat(b')')? {
                let key = self.word()?;
                let parameter = match self.lex.raw(key) {
                    b"offset" => &mut offset,
                    b"scale" => &mut scale,
                    b"customData" => {
                        return Err(key.invalid("USDA reference customData is unsupported"));
                    }
                    _ => return Err(key.invalid("expected USDA arc offset or scale")),
                };
                self.expect(b'=')?;
                let token = self.token;
                let value = self.numeric(Literal::Double)?;
                if parameter.replace(finite_number(&value, token)?).is_some() {
                    return Err(key.invalid("duplicate USDA arc offset or scale"));
                }
                self.statement_end(Some(b')'))?;
            }
        }
        Reference {
            asset,
            target,
            offset: offset.unwrap_or(0.0),
            scale: scale.unwrap_or(1.0),
        }
        .into_value(self.budget)
    }
}

fn float32(token: Token, text: &str) -> Result<f32, ImportError> {
    let integer = if text == "-0" {
        None
    } else if text.starts_with('-') {
        parse_i64(text).ok().map(|value| value as f32)
    } else {
        parse_u64(text).ok().map(|value| value as f32)
    };
    Ok(match integer {
        Some(value) => value,
        None => float64(token, text)? as f32,
    })
}

fn float64(token: Token, text: &str) -> Result<f64, ImportError> {
    parse_f64(text).map_err(|_| token.invalid("invalid USDA number"))
}

struct Sample<'a> {
    time: f64,
    ordinal: usize,
    entry: (Value<'a>, Value<'a>),
}

impl Ord for Sample<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        // All times are finite. Earlier times and later opinions sort first in the heap.
        other
            .time
            .partial_cmp(&self.time)
            .expect("finite time samples")
            .then(self.ordinal.cmp(&other.ordinal))
    }
}

impl PartialOrd for Sample<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Sample<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Sample<'_> {}

fn order_samples<'a>(
    entries: &mut Vec<(Value<'a>, Value<'a>)>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    const STORAGE: &str = "USDA time sample ordering";
    let count = entries.len();
    let bytes = count
        .checked_mul(size_of::<Sample<'_>>())
        .ok_or_else(|| ImportError::invalid_data("USDA sample ordering size overflow"))?;
    let _scratch = ctx.reserve_bytes(STORAGE, bytes as u64)?;
    let mut queue = BinaryHeap::new();
    queue
        .try_reserve_exact(count)
        .map_err(|_| ImportError::allocation(STORAGE, count))?;
    for (ordinal, entry) in entries.drain(..).enumerate() {
        if ordinal.is_multiple_of(1024) {
            ctx.check_cancelled()?;
        }
        let time = entry.0.number().expect("numeric sample key");
        queue.push(Sample {
            time,
            ordinal,
            entry,
        });
    }
    let mut previous = f64::NEG_INFINITY;
    for index in 0..count {
        if index.is_multiple_of(1024) {
            ctx.check_cancelled()?;
        }
        let sample = queue.pop().expect("one heap entry per authored key");
        if sample.time > previous {
            previous = sample.time;
            entries.push(sample.entry);
        } else if let Some((key, _)) = entries.last_mut() {
            // A map update replaces the value while retaining the first key's sign of zero.
            *key = sample.entry.0;
        }
    }
    Ok(())
}

fn finite_number(value: &Value<'_>, token: Token) -> Result<f64, ImportError> {
    value
        .number()
        .filter(|number| number.is_finite())
        .ok_or_else(|| token.invalid("expected a finite USDA sample time or layer offset"))
}

fn parse_bool(value: &str) -> Option<bool> {
    if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes") || value == "1" {
        Some(true)
    } else if value.eq_ignore_ascii_case("false")
        || value.eq_ignore_ascii_case("no")
        || value == "0"
    {
        Some(false)
    } else {
        None
    }
}
