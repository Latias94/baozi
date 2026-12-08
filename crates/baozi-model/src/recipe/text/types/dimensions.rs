use std::fmt;

use super::{TypeError, ValueDimension};

// Values use meters, kilograms, seconds and degrees internally.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::recipe::text) struct Dim {
    pub(in crate::recipe::text) len: i8,
    pub(in crate::recipe::text) mass: i8,
    pub(in crate::recipe::text) time: i8,
    pub(in crate::recipe::text) ang: i8,
}

impl Dim {
    pub(in crate::recipe::text) const FLOAT: Self = Self::new(0, 0, 0, 0);
    pub(in crate::recipe::text) const LENGTH: Self = Self::new(1, 0, 0, 0);
    pub(in crate::recipe::text) const ANGLE: Self = Self::new(0, 0, 0, 1);
    pub(in crate::recipe::text) const MASS: Self = Self::new(0, 1, 0, 0);
    pub(in crate::recipe::text) const TIME: Self = Self::new(0, 0, 1, 0);
    pub(in crate::recipe::text) const DENSITY: Self = Self::new(-3, 1, 0, 0);
    pub(in crate::recipe::text) const FORCE: Self = Self::new(1, 1, -2, 0);
    pub(in crate::recipe::text) const TORQUE: Self = Self::new(2, 1, -2, 0);
    pub(in crate::recipe::text) const SPEED: Self = Self::new(1, 0, -1, 0);
    pub(in crate::recipe::text) const ANGULAR_SPEED: Self = Self::new(0, 0, -1, 1);
    pub(super) const LENGTH_TIMES_ANGLE: Self = Self::new(1, 0, 0, 1);

    const NAMES: [(&str, Self); 10] = [
        ("float", Self::FLOAT),
        ("length", Self::LENGTH),
        ("angle", Self::ANGLE),
        ("mass", Self::MASS),
        ("time", Self::TIME),
        ("density", Self::DENSITY),
        ("force", Self::FORCE),
        ("torque", Self::TORQUE),
        ("speed", Self::SPEED),
        ("angular_speed", Self::ANGULAR_SPEED),
    ];

    const fn new(len: i8, mass: i8, time: i8, ang: i8) -> Self {
        Self {
            len,
            mass,
            time,
            ang,
        }
    }

    pub(in crate::recipe::text) fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find_map(|&(key, dim)| (key == name).then_some(dim))
    }

    pub(super) fn combine(self, other: Self, multiply: bool) -> Result<Self, TypeError> {
        let apply = if multiply {
            i8::checked_add
        } else {
            i8::checked_sub
        };
        let exponent = |a, b| {
            apply(a, b).ok_or_else(|| {
                TypeError::new(
                    "bzi.dimension_overflow",
                    "dimension exponent exceeds i8 range",
                )
            })
        };
        Ok(Self::new(
            exponent(self.len, other.len)?,
            exponent(self.mass, other.mass)?,
            exponent(self.time, other.time)?,
            exponent(self.ang, other.ang)?,
        ))
    }

    pub(super) fn sqrt(self) -> Result<Self, TypeError> {
        if self.ang != 0
            || [self.len, self.mass, self.time]
                .iter()
                .any(|power| power % 2 != 0)
        {
            return Err(TypeError::new(
                "bzi.dimension_mismatch",
                "sqrt requires even length, mass, and time exponents and no angle dimension",
            ));
        }
        Ok(Self::new(self.len / 2, self.mass / 2, self.time / 2, 0))
    }
}

impl From<ValueDimension> for Dim {
    fn from(dimension: ValueDimension) -> Self {
        match dimension {
            ValueDimension::LengthMeters => Self::LENGTH,
            ValueDimension::AngleDegrees => Self::ANGLE,
            ValueDimension::AreaSquareMeters => Self::new(2, 0, 0, 0),
            _ => Self::FLOAT,
        }
    }
}

impl fmt::Display for Dim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((name, _)) = Self::NAMES.iter().find(|(_, dim)| dim == self) {
            return f.write_str(name);
        }
        write!(
            f,
            "m^{} kg^{} s^{} deg^{}",
            self.len, self.mass, self.time, self.ang
        )
    }
}
