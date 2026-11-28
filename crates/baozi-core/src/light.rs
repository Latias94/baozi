use core::f32::consts::FRAC_PI_2;

use crate::{LocalAxes, MetadataMap};

/// A light definition whose placement is supplied by its referencing node.
///
/// The default is a black directional light with zero intensity.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Light {
    pub name: Option<String>,
    pub kind: LightKind,
    pub local_axes: LocalAxes,
    /// Source-authored linear RGB, stored independently of intensity.
    pub color: [f32; 3],
    pub intensity: f32,
    pub attenuation: Option<LegacyAttenuation>,
    pub metadata: MetadataMap,
}

impl Light {
    /// Creates a light with the given shape, linear RGB color, and intensity.
    pub fn new(kind: LightKind, color: [f32; 3], intensity: f32) -> Self {
        Self {
            kind,
            color,
            intensity,
            ..Self::default()
        }
    }

    /// Checks emission, shape, and optional attenuation coefficients.
    pub fn is_valid(&self) -> bool {
        nonnegative_finite(self.intensity)
            && self.color.into_iter().all(nonnegative_finite)
            && self.kind.is_valid()
            && self.local_axes.is_valid()
            && self.attenuation.is_none_or(|attenuation| {
                let coefficients = [
                    attenuation.constant,
                    attenuation.linear,
                    attenuation.quadratic,
                ];
                coefficients.into_iter().all(nonnegative_finite)
                    && coefficients.into_iter().any(|value| value > 0.0)
            })
    }
}

/// The shape of a light. Ranges and dimensions use scene length units.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LightKind {
    #[default]
    Directional,
    Point {
        /// `None` represents an unlimited range.
        range: Option<f32>,
    },
    Spot {
        /// `None` represents an unlimited range.
        range: Option<f32>,
        /// Inner cone half-angle in radians.
        inner_cone_angle: f32,
        /// Outer cone half-angle in radians.
        outer_cone_angle: f32,
    },
    Ambient,
    /// A rectangular emitter.
    Area {
        width: f32,
        height: f32,
    },
}

impl LightKind {
    fn is_valid(self) -> bool {
        match self {
            Self::Directional | Self::Ambient => true,
            Self::Point { range } => range.is_none_or(positive_finite),
            Self::Spot {
                range,
                inner_cone_angle,
                outer_cone_angle,
            } => {
                range.is_none_or(positive_finite)
                    && inner_cone_angle >= 0.0
                    && inner_cone_angle <= outer_cone_angle
                    && outer_cone_angle > 0.0
                    && outer_cone_angle <= FRAC_PI_2
            }
            Self::Area { width, height } => positive_finite(width) && positive_finite(height),
        }
    }
}

/// Coefficients for `1 / (constant + linear * d + quadratic * d^2)` at distance `d`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LegacyAttenuation {
    pub constant: f32,
    pub linear: f32,
    pub quadratic: f32,
}

impl Default for LegacyAttenuation {
    fn default() -> Self {
        Self {
            constant: 1.0,
            linear: 0.0,
            quadratic: 0.0,
        }
    }
}

fn positive_finite(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn nonnegative_finite(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}
