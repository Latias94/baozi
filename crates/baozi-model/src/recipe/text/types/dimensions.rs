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
    pub(in crate::recipe::text) const AREA: Self = Self::new(2, 0, 0, 0);
    pub(in crate::recipe::text) const VOLUME: Self = Self::new(3, 0, 0, 0);
    pub(in crate::recipe::text) const PRESSURE: Self = Self::new(-1, 1, -2, 0);
    pub(in crate::recipe::text) const INERTIA: Self = Self::new(2, 1, 0, 0);
    pub(in crate::recipe::text) const STIFFNESS: Self = Self::new(0, 1, -2, 0);
    pub(in crate::recipe::text) const ROTATIONAL_STIFFNESS: Self = Self::new(2, 1, -2, -1);
    pub(in crate::recipe::text) const DAMPING: Self = Self::new(0, 1, -1, 0);
    pub(in crate::recipe::text) const ROTATIONAL_DAMPING: Self = Self::new(2, 1, -1, -1);
    pub(in crate::recipe::text) const POWER: Self = Self::new(2, 1, -3, 0);
    pub(in crate::recipe::text) const ACCELERATION: Self = Self::new(1, 0, -2, 0);
    pub(in crate::recipe::text) const ANGULAR_ACCELERATION: Self = Self::new(0, 0, -2, 1);
    pub(in crate::recipe::text) const TORQUE_TIMES_TIME: Self = Self::new(2, 1, -1, 0);
    pub(in crate::recipe::text) const FORCE_TIMES_TIME: Self = Self::new(1, 1, -1, 0);
    pub(super) const LENGTH_TIMES_ANGLE: Self = Self::new(1, 0, 0, 1);

    const NAMES: &[(&str, Self)] = &[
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
        ("area", Self::AREA),
        ("volume", Self::VOLUME),
        ("pressure", Self::PRESSURE),
        ("inertia", Self::INERTIA),
        ("stiffness", Self::STIFFNESS),
        ("rotational_stiffness", Self::ROTATIONAL_STIFFNESS),
        ("damping", Self::DAMPING),
        ("rotational_damping", Self::ROTATIONAL_DAMPING),
        ("power", Self::POWER),
        ("energy", Self::TORQUE),
        ("acceleration", Self::ACCELERATION),
        ("angular_acceleration", Self::ANGULAR_ACCELERATION),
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

    pub(in crate::recipe::text) fn combine(
        self,
        other: Self,
        multiply: bool,
    ) -> Result<Self, TypeError> {
        let apply = if multiply {
            i8::checked_add
        } else {
            i8::checked_sub
        };
        let exponent = |a, b| apply(a, b).ok_or_else(dimension_overflow);
        Ok(Self::new(
            exponent(self.len, other.len)?,
            exponent(self.mass, other.mass)?,
            exponent(self.time, other.time)?,
            exponent(self.ang, other.ang)?,
        ))
    }

    pub(in crate::recipe::text) fn pow(self, power: i64) -> Result<Self, TypeError> {
        let exponent = |exp: i8| {
            i64::from(exp)
                .checked_mul(power)
                .and_then(|value| i8::try_from(value).ok())
                .ok_or_else(dimension_overflow)
        };
        Ok(Self::new(
            exponent(self.len)?,
            exponent(self.mass)?,
            exponent(self.time)?,
            exponent(self.ang)?,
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

    pub(super) fn angle_bridge(self, actual: Self) -> Option<&'static str> {
        if (self.len, self.mass, self.time) != (actual.len, actual.mass, actual.time) {
            return None;
        }
        match i16::from(actual.ang) - i16::from(self.ang) {
            1 => Some("Divide by 1rad (e.g. `x / 1rad`)"),
            2 => Some("Divide by 1rad twice (e.g. `x / (1rad * 1rad)`)"),
            -1 => Some("Multiply by 1rad (e.g. `x * 1rad`)"),
            -2 => Some("Multiply by 1rad twice (e.g. `x * 1rad * 1rad`)"),
            _ => None,
        }
    }
}

fn dimension_overflow() -> TypeError {
    TypeError::new(
        "bzi.dimension_overflow",
        "dimension exponent exceeds i8 range",
    )
}

impl From<ValueDimension> for Dim {
    fn from(dimension: ValueDimension) -> Self {
        match dimension {
            ValueDimension::LengthMeters => Self::LENGTH,
            ValueDimension::AngleDegrees => Self::ANGLE,
            ValueDimension::AreaSquareMeters => Self::AREA,
            ValueDimension::Seconds => Self::TIME,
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
