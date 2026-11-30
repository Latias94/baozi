use core::f32::consts::FRAC_PI_2;

use crate::{LocalAxes, MetadataMap};

/// A light definition whose placement is supplied by its referencing node.
///
/// The default is a black directional light with zero intensity.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Light {
    /// Optional display name of the light.
    pub name: Option<String>,
    /// Shape of the emitter, including any authored range or cone.
    pub kind: LightKind,
    /// Emission reference axes expressed in the placing node's local frame.
    pub local_axes: LocalAxes,
    /// Source-authored linear RGB, stored independently of intensity.
    pub color: [f32; 3],
    /// Finite, nonnegative intensity in source units. glTF uses lux for directional lights,
    /// candela for point lights, and peak candela for spot lights.
    pub intensity: f32,
    /// Optional authored polynomial attenuation coefficients.
    pub attenuation: Option<LegacyAttenuation>,
    /// Application or source metadata attached to the light.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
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

    /// Checks emission, shape, local axes, and optional attenuation coefficients.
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
    /// Parallel light emitted along the local forward axis.
    #[default]
    Directional,
    /// Light emitted in all directions from the node origin.
    Point {
        /// Positive, finite range. `None` represents an unlimited range.
        range: Option<f32>,
    },
    /// A cone of light from the node origin along the local forward axis.
    Spot {
        /// Positive, finite range. `None` represents an unlimited range.
        range: Option<f32>,
        /// Inner cone half-angle in radians, from zero through the outer half-angle.
        inner_cone_angle: f32,
        /// Outer cone half-angle in radians, greater than zero and at most π/2.
        outer_cone_angle: f32,
    },
    /// Nondirectional ambient contribution.
    Ambient,
    /// A rectangular emitter.
    Area {
        /// Positive, finite full width of the emitter.
        width: f32,
        /// Positive, finite full height of the emitter.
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

/// Coefficients for `1 / (constant + linear * d + quadratic * d^2)`, with `d` in scene length units.
/// All coefficients must be finite and nonnegative, and at least one must be positive.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LegacyAttenuation {
    /// Distance-independent term in the denominator.
    pub constant: f32,
    /// Coefficient of distance in the denominator.
    pub linear: f32,
    /// Coefficient of squared distance in the denominator.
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
