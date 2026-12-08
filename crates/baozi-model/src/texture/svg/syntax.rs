use std::ops::{Add, Mul, Sub};

use crate::error::ModelError;

use super::{invalid, limit};

// Keep affine products, curve distances and gradient calculations in a safe f64 range.
const MAX_COORDINATE: f64 = 1e30;
const MAX_NUMBER_BYTES: usize = 96;

pub(super) fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

pub(super) fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_ascii() && space(c as u8))
}

pub(super) fn number_prefix(text: &str) -> Result<(f64, &str), ModelError> {
    let bytes = text.as_bytes();
    let bytes = &bytes[..bytes.len().min(MAX_NUMBER_BYTES + 1)];
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits = |end: &mut usize| {
        let start = *end;
        while bytes.get(*end).is_some_and(u8::is_ascii_digit) {
            *end += 1;
        }
        *end - start
    };
    let mut count = digits(&mut end);
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        count += digits(&mut end);
    }
    if count == 0 {
        return Err(invalid("expected a number"));
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        end += 1;
        end += usize::from(matches!(bytes.get(end), Some(b'+' | b'-')));
        if digits(&mut end) == 0 {
            return Err(invalid("number exponent is missing digits"));
        }
    }
    if end > MAX_NUMBER_BYTES {
        return Err(limit("number token is too long"));
    }
    let value = text[..end]
        .parse::<f64>()
        .map_err(|_| invalid("invalid number"))?;
    if value.abs() > MAX_COORDINATE || !value.is_finite() {
        return Err(invalid("number is outside the supported finite range"));
    }
    Ok((value, &text[end..]))
}

#[derive(Clone, Copy)]
pub(super) enum Length {
    Number(f64),
    Fraction(f64),
}

impl Length {
    pub(super) fn parse(text: &str) -> Result<Self, ModelError> {
        let (value, unit) = number_prefix(trim(text))?;
        match unit {
            "" | "px" => Ok(Self::Number(value)),
            "%" => Ok(Self::Fraction(value * 0.01)),
            _ => Err(invalid("length must use user units, px or percent")),
        }
    }

    pub(super) fn resolve(self, span: f64) -> f64 {
        match self {
            Self::Number(value) => value,
            Self::Fraction(value) => value * span,
        }
    }
}

pub(super) fn opacity(text: &str) -> Result<f32, ModelError> {
    let (value, suffix) = number_prefix(trim(text))?;
    match suffix {
        "" => Ok(value.clamp(0.0, 1.0) as f32),
        "%" => Ok((value * 0.01).clamp(0.0, 1.0) as f32),
        _ => Err(invalid(
            "opacity or stop offset must be a number or percentage",
        )),
    }
}

pub(super) struct Numbers<'a> {
    rest: &'a str,
    after_number: bool,
    compact: bool,
}

impl<'a> Numbers<'a> {
    pub(super) fn new(rest: &'a str) -> Self {
        Self {
            rest,
            after_number: false,
            compact: false,
        }
    }

    pub(super) fn path(rest: &'a str) -> Self {
        Self {
            compact: true,
            ..Self::new(rest)
        }
    }

    pub(super) fn command(&mut self) -> Option<u8> {
        let text = trim_start(self.rest);
        let command = *text.as_bytes().first()?;
        if !command.is_ascii_alphabetic() {
            return None;
        }
        self.rest = &text[1..];
        self.after_number = false;
        Some(command)
    }

    pub(super) fn is_empty(&self) -> bool {
        trim_start(self.rest).is_empty()
    }

    pub(super) fn next(&mut self) -> Result<Option<f64>, ModelError> {
        let mut text = trim_start(self.rest);
        if text.is_empty() {
            return Ok(None);
        }
        if let Some(after_comma) = text.strip_prefix(',') {
            if !self.after_number {
                return Err(invalid("unexpected comma before a number"));
            }
            text = trim_start(after_comma);
        } else if self.after_number
            && text.len() == self.rest.len()
            && !(self.compact && text.starts_with(['+', '-', '.']))
        {
            return Err(invalid("missing number separator"));
        }
        let (value, rest) = number_prefix(text)?;
        self.rest = rest;
        self.after_number = true;
        Ok(Some(value))
    }

    pub(super) fn required(&mut self) -> Result<f64, ModelError> {
        self.next()?.ok_or_else(|| invalid("expected a number"))
    }

    pub(super) fn point(&mut self) -> Result<Point, ModelError> {
        Ok(Point::new(self.required()?, self.required()?))
    }
}

pub(super) fn trim_start(text: &str) -> &str {
    text.trim_start_matches(|c: char| c.is_ascii() && space(c as u8))
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Point {
    pub(super) x: f64,
    pub(super) y: f64,
}

impl Point {
    pub(super) const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub(super) fn dot(self, rhs: Self) -> f64 {
        self.x * rhs.x + self.y * rhs.y
    }

    pub(super) fn cross(self, rhs: Self) -> f64 {
        self.x * rhs.y - self.y * rhs.x
    }

    pub(super) fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub(super) fn checked(self) -> Result<Self, ModelError> {
        if [self.x, self.y]
            .into_iter()
            .all(|value| value.abs() <= MAX_COORDINATE)
        {
            Ok(self)
        } else {
            Err(invalid("point is outside the supported finite range"))
        }
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Mul<f64> for Point {
    type Output = Self;

    fn mul(self, factor: f64) -> Self {
        Self::new(self.x * factor, self.y * factor)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub(super) min: Point,
    pub(super) max: Point,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: Point::new(f64::INFINITY, f64::INFINITY),
            max: Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        }
    }
}

impl Bounds {
    pub(super) fn include(&mut self, point: Point) {
        self.min.x = self.min.x.min(point.x);
        self.min.y = self.min.y.min(point.y);
        self.max.x = self.max.x.max(point.x);
        self.max.y = self.max.y.max(point.y);
    }

    pub(super) fn size(self) -> Point {
        self.max - self.min
    }
}

#[derive(Clone, Copy)]
pub(super) struct Affine {
    x: Point,
    y: Point,
    offset: Point,
}

impl Affine {
    pub(super) const IDENTITY: Self = Self {
        x: Point::new(1.0, 0.0),
        y: Point::new(0.0, 1.0),
        offset: Point::new(0.0, 0.0),
    };

    pub(super) fn translate(offset: Point) -> Self {
        Self {
            offset,
            ..Self::IDENTITY
        }
    }

    pub(super) fn scale(size: Point) -> Self {
        Self {
            x: Point::new(size.x, 0.0),
            y: Point::new(0.0, size.y),
            ..Self::IDENTITY
        }
    }

    fn rotate(degrees: f64) -> Self {
        let (sin, cos) = (degrees % 360.0).to_radians().sin_cos();
        Self {
            x: Point::new(cos, sin),
            y: Point::new(-sin, cos),
            ..Self::IDENTITY
        }
    }

    pub(super) fn point(self, value: Point) -> Point {
        self.vector(value) + self.offset
    }

    pub(super) fn vector(self, value: Point) -> Point {
        self.x * value.x + self.y * value.y
    }

    /// Applies `rhs` first, per SVG's column-vector transform convention.
    pub(super) fn compose(self, rhs: Self) -> Self {
        Self {
            x: self.vector(rhs.x),
            y: self.vector(rhs.y),
            offset: self.point(rhs.offset),
        }
    }

    pub(super) fn checked(self) -> Result<Self, ModelError> {
        self.x.checked()?;
        self.y.checked()?;
        self.offset.checked()?;
        Ok(self)
    }

    pub(super) fn determinant(self) -> f64 {
        self.x.cross(self.y)
    }

    pub(super) fn inverse(self) -> Result<Option<Self>, ModelError> {
        let det = self.determinant();
        if det == 0.0 {
            return Ok(None);
        }
        let mut inverse = Self {
            x: Point::new(self.y.y / det, -self.x.y / det),
            y: Point::new(-self.y.x / det, self.x.x / det),
            offset: Point::default(),
        };
        inverse.offset = inverse.vector(self.offset) * -1.0;
        inverse.checked().map(Some)
    }
}

pub(super) fn transform(text: &str) -> Result<Affine, ModelError> {
    if text.len() > 8192 {
        return Err(limit("transform list is too long"));
    }
    let mut text = trim(text);
    let mut matrix = Affine::IDENTITY;
    if text == "none" {
        return Ok(matrix);
    }
    while !text.is_empty() {
        let (name, after_open) = text
            .split_once('(')
            .ok_or_else(|| invalid("expected a transform function"))?;
        let (arguments, after_close) = after_open
            .split_once(')')
            .ok_or_else(|| invalid("unclosed transform function"))?;
        let mut numbers = Numbers::new(arguments);
        let mut args = [0.0; 6];
        let mut count = 0;
        while let Some(number) = numbers.next()? {
            *args
                .get_mut(count)
                .ok_or_else(|| invalid("too many transform arguments"))? = number;
            count += 1;
        }
        let next = match (trim(name), &args[..count]) {
            ("translate", [x]) => Affine::translate(Point::new(*x, 0.0)),
            ("translate", [x, y]) => Affine::translate(Point::new(*x, *y)),
            ("scale", [s]) => Affine::scale(Point::new(*s, *s)),
            ("scale", [x, y]) => Affine::scale(Point::new(*x, *y)),
            ("rotate", [angle]) => Affine::rotate(*angle),
            ("rotate", [angle, x, y]) => {
                let center = Point::new(*x, *y);
                Affine::translate(center)
                    .compose(Affine::rotate(*angle))
                    .compose(Affine::translate(center * -1.0))
            }
            ("matrix", [a, b, c, d, e, f]) => Affine {
                x: Point::new(*a, *b),
                y: Point::new(*c, *d),
                offset: Point::new(*e, *f),
            },
            _ => return Err(invalid("unsupported transform function or argument count")),
        };
        matrix = matrix.compose(next).checked()?;
        text = trim_start(after_close);
        if let Some(rest) = text.strip_prefix(',') {
            text = trim_start(rest);
            if text.is_empty() {
                return Err(invalid("trailing comma in transform list"));
            }
        }
    }
    Ok(matrix)
}
