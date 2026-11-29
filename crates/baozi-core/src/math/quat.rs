use std::ops::{Mul, Neg};

use super::vec::Vec3;

/// A quaternion in XYZW order, with the scalar component last.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "bytemuck", derive(bytemuck::Pod, bytemuck::Zeroable))]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Quat {
    /// Coefficient of the first imaginary component.
    pub x: f32,
    /// Coefficient of the second imaginary component.
    pub y: f32,
    /// Coefficient of the third imaginary component.
    pub z: f32,
    /// Real scalar component.
    pub w: f32,
}

impl Quat {
    /// Unit quaternion representing zero rotation.
    pub const IDENTITY: Self = Self::from_xyzw(0.0, 0.0, 0.0, 1.0);

    /// Stores the given imaginary components and scalar `w` as supplied.
    pub const fn from_xyzw(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    /// Constructs a quaternion from components in `[x, y, z, w]` order.
    pub const fn from_array([x, y, z, w]: [f32; 4]) -> Self {
        Self::from_xyzw(x, y, z, w)
    }

    /// Returns the components in `[x, y, z, w]` order.
    pub const fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }

    /// Returns whether every component is finite.
    pub fn is_finite(self) -> bool {
        self.to_array().into_iter().all(f32::is_finite)
    }

    /// Returns the Euclidean norm, computed in `f64` and rounded to `f32`.
    pub fn length(self) -> f32 {
        self.dot_f64(self).sqrt() as f32
    }

    /// Returns the squared Euclidean norm as `f32`.
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// Returns a unit quaternion, or `None` for a zero or non-finite input.
    pub fn normalize(self) -> Option<Self> {
        self.normalize_f64()
            .map(|parts| Self::from_array(parts.map(|part| part as f32)))
    }

    fn normalize_f64(self) -> Option<[f64; 4]> {
        let parts = self.to_array().map(f64::from);
        let length = Self::norm_f64(parts);
        (length > 0.0 && length.is_finite()).then(|| parts.map(|part| part / length))
    }

    fn norm_f64(parts: [f64; 4]) -> f64 {
        parts
            .into_iter()
            .map(|part| part * part)
            .sum::<f64>()
            .sqrt()
    }

    /// Normalizes the quaternion, substituting the identity for an invalid input.
    pub fn normalize_or_identity(self) -> Self {
        self.normalize().unwrap_or(Self::IDENTITY)
    }

    /// Returns the conjugate by negating the three imaginary components.
    pub const fn conjugate(self) -> Self {
        Self::from_xyzw(-self.x, -self.y, -self.z, self.w)
    }

    /// Returns the component-wise dot product, accumulated in `f64` and rounded to `f32`.
    pub fn dot(self, other: Self) -> f32 {
        self.dot_f64(other) as f32
    }

    fn dot_f64(self, other: Self) -> f64 {
        self.to_array()
            .into_iter()
            .zip(other.to_array())
            .map(|(left, right)| f64::from(left) * f64::from(right))
            .sum()
    }

    /// Returns the multiplicative inverse when it can be stored as a finite quaternion.
    pub fn inverse(self) -> Option<Self> {
        let norm_squared = self.dot_f64(self);
        if norm_squared == 0.0 || !norm_squared.is_finite() {
            return None;
        }
        let inverse = Self::from_array(
            self.conjugate()
                .to_array()
                .map(|part| (f64::from(part) / norm_squared) as f32),
        );
        inverse.is_finite().then_some(inverse)
    }

    /// Interpolates normalized rotations along their shortest arc.
    ///
    /// Zero or non-finite endpoints are treated as the identity. Factors outside
    /// `0..=1` extrapolate. Factors of exactly zero or one return the corresponding
    /// normalized endpoint without changing its sign. A non-finite factor returns
    /// the normalized start.
    pub fn slerp(self, other: Self, factor: f32) -> Self {
        let identity = Self::IDENTITY.to_array().map(f64::from);
        let narrow = |parts: [f64; 4]| Self::from_array(parts.map(|part| part as f32));
        let start = self.normalize_f64().unwrap_or(identity);
        if factor == 0.0 || !factor.is_finite() {
            return narrow(start);
        }
        let mut end = other.normalize_f64().unwrap_or(identity);
        if factor == 1.0 {
            return narrow(end);
        }
        if start
            .into_iter()
            .zip(end)
            .map(|(left, right)| left * right)
            .sum::<f64>()
            < 0.0
        {
            end = end.map(|part| -part);
        }
        let factor = f64::from(factor);
        let delta = std::array::from_fn(|lane| end[lane] - start[lane]);
        let sum = std::array::from_fn(|lane| end[lane] + start[lane]);
        let chord = Self::norm_f64(delta);
        let angle = 2.0 * chord.atan2(Self::norm_f64(sum));
        let phase = factor * angle;
        let blended = if angle <= 1e-7 && phase.abs() <= 1e-4 {
            std::array::from_fn(|lane| start[lane] + delta[lane] * factor)
        } else {
            let (sin, cos) = phase.sin_cos();
            let sine_ratio = sin / angle.sin();
            let one_minus_cosine = 0.5 * chord * chord;
            std::array::from_fn(|lane| {
                start[lane] * cos + (delta[lane] + start[lane] * one_minus_cosine) * sine_ratio
            })
        };
        let length = Self::norm_f64(blended);
        narrow(blended.map(|part| part / length))
    }

    /// Any finite, nonzero quaternion can represent a rotation.
    pub fn is_admissible_rotation(self) -> bool {
        self.is_finite() && self.to_array().into_iter().any(|value| value != 0.0)
    }
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl From<[f32; 4]> for Quat {
    fn from(values: [f32; 4]) -> Self {
        Self::from_array(values)
    }
}

impl From<Quat> for [f32; 4] {
    fn from(quaternion: Quat) -> Self {
        quaternion.to_array()
    }
}

impl Mul for Quat {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let lhs_imag = Vec3::new(self.x, self.y, self.z);
        let rhs_imag = Vec3::new(rhs.x, rhs.y, rhs.z);
        let imag = lhs_imag * rhs.w + rhs_imag * self.w + lhs_imag.cross(rhs_imag);
        Self::from_xyzw(
            imag.x,
            imag.y,
            imag.z,
            self.w * rhs.w - lhs_imag.dot(rhs_imag),
        )
    }
}

impl Neg for Quat {
    type Output = Self;

    fn neg(self) -> Self {
        Self::from_xyzw(-self.x, -self.y, -self.z, -self.w)
    }
}
