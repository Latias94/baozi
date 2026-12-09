use serde::{Deserialize, Serialize};

use super::is_default;

/// An ordered track of local TRS or morph weight samples.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationTrackDef {
    /// Name of the clip receiving this track, or `None` for the default clip.
    #[serde(default)]
    pub clip: Option<String>,
    /// Placement or joint name, or a placement with an optional mesh selector for morph tracks.
    pub target: String,
    /// Strictly increasing key times in seconds.
    pub timestamps: Vec<f64>,
    /// Sampling rule between adjacent keys.
    #[serde(default)]
    pub interpolation: TrackInterpolation,
    /// One property with one value per timestamp.
    pub values: TrackValues,
}

/// Interpolation rule for recipe animation tracks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum TrackInterpolation {
    /// Linearly interpolates consecutive values.
    #[default]
    Linear,
    /// Holds the last value until the next timestamp.
    Step,
    /// Spherically interpolates quaternion rotations.
    Slerp,
}

/// Sample values for the property targeted by a recipe animation track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum TrackValues {
    /// Parent-frame translations in meters.
    Translation(Vec<[f32; 3]>),
    /// Local quaternion rotations in XYZW component order.
    Rotation(Vec<[f32; 4]>),
    /// Local scale factors along X, Y, and Z.
    Scale(Vec<[f32; 3]>),
    /// Absolute local rotations about one fixed axis with unwrapped angles.
    AxisAngleDeg {
        /// Direction of the rotation axis.
        axis: [f64; 3],
        /// Signed angles in degrees, one per timestamp.
        angles_deg: Vec<f64>,
    },
    /// Absolute local rotations composed in the specified intrinsic Euler order.
    EulerDeg {
        /// Order of rotations about local axes.
        order: EulerOrderDef,
        /// Unwrapped angles in degrees in `[x, y, z]` order, one row per timestamp.
        values: Vec<[f64; 3]>,
    },
    /// Weight samples for one morph target on a placed mesh instance.
    MorphWeight {
        /// Morph target name, optionally qualified with a mesh name or ordinal.
        channel: String,
        /// Finite weights in timestamp order.
        values: Vec<f32>,
    },
}

impl AnimationTrackDef {
    pub(crate) fn validate_morph(&self) -> Result<(), crate::ModelError> {
        let TrackValues::MorphWeight { channel, values } = &self.values else {
            return Ok(());
        };
        let invalid = |message| crate::rig::invalid(message).at_node(&self.target);
        if channel.is_empty() {
            return Err(invalid("morph_weight requires a nonempty channel"));
        }
        if self.interpolation == TrackInterpolation::Slerp {
            return Err(invalid("morph_weight interpolation must be linear or step"));
        }
        if values.is_empty()
            || values.len() != self.timestamps.len()
            || values.iter().any(|v| !v.is_finite())
        {
            return Err(invalid(
                "morph_weight requires one finite value per timestamp",
            ));
        }
        if self.timestamps.iter().any(|t| !t.is_finite() || *t < 0.0)
            || self.timestamps.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(invalid(
                "morph_weight timestamps must be finite, nonnegative and strictly increasing",
            ));
        }
        Ok(())
    }
}

/// Order of intrinsic rotations about the local axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EulerOrderDef {
    /// Intrinsic X, then Y, then Z.
    Xyz,
    /// Intrinsic X, then Z, then Y.
    Xzy,
    /// Intrinsic Y, then X, then Z.
    Yxz,
    /// Intrinsic Y, then Z, then X.
    Yzx,
    /// Intrinsic Z, then X, then Y.
    Zxy,
    /// Intrinsic Z, then Y, then X.
    Zyx,
}

/// Sampling rule outside a motion channel's keyed time range.
///
/// glTF and USD clamp non-clamping curves with `gltf.animation_extrapolation`
/// and `usd.animation_extrapolation`, respectively.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum TrackExtrapolation {
    /// Hold the nearest endpoint.
    #[default]
    Clamp,
    /// Repeat the channel over its keyed time range.
    Repeat,
    /// Alternate forward and backward playback over the keyed time range.
    PingPong,
}

/// A procedural motion targeting the authored TRS of a placement or joint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum MotionDef {
    /// Rotates about a fixed local axis, relative to the authored rotation.
    Spin {
        /// Name of the clip receiving this motion.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        /// Placement or joint name driven by the motion.
        target: String,
        /// Direction of the local rotation axis.
        axis: [f64; 3],
        /// Start of the motion in seconds.
        start_time: f64,
        /// Positive duration in seconds.
        duration: f64,
        /// Signed starting offset from the authored rotation in degrees.
        start_angle_deg: f64,
        /// Signed rotation from start to end in degrees.
        angle_deg: f64,
        /// Step limit in degrees, in `(0, 90]`.
        #[serde(
            default = "default_max_step_deg",
            skip_serializing_if = "default_spin_step"
        )]
        max_step_deg: f64,
        /// Sampling rule outside the keyed time range.
        #[serde(default, skip_serializing_if = "is_default")]
        extrapolation: TrackExtrapolation,
    },
    /// Applies a sinusoidal offset to one authored TRS property.
    Oscillate {
        /// Name of the clip receiving this motion.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        /// Placement or joint name driven by the motion.
        target: String,
        /// Property and direction of the oscillation.
        channel: OscillationChannel,
        /// Amplitude in degrees for rotation, meters for translation or a fraction for scale.
        amplitude: f64,
        /// Positive number of cycles, including fractional cycles.
        cycles: f64,
        /// Starting phase of the sine wave in degrees.
        phase_deg: f64,
        /// Start of the motion in seconds.
        start_time: f64,
        /// Positive duration in seconds.
        duration: f64,
        /// Minimum sampling density per cycle, in `4..=256`.
        #[serde(
            default = "default_samples_per_cycle",
            skip_serializing_if = "default_oscillation_sampling"
        )]
        samples_per_cycle: usize,
        /// Sampling rule outside the keyed time range.
        #[serde(default, skip_serializing_if = "is_default")]
        extrapolation: TrackExtrapolation,
    },
    /// Moves the authored translation around an axis in parent space.
    Orbit {
        /// Name of the clip receiving this motion.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        /// Placement or joint name driven by the motion.
        target: String,
        /// Center of the orbit in parent space.
        center: [f64; 3],
        /// Direction of the orbit axis in parent space.
        axis: [f64; 3],
        /// Start of the motion in seconds.
        start_time: f64,
        /// Positive duration in seconds.
        duration: f64,
        /// Signed sweep angle in degrees.
        angle_deg: f64,
        /// Whether local +Z follows the signed tangent and local +Y follows the axis.
        /// A tangent requires a nonzero sweep.
        orient_to_tangent: bool,
        /// Minimum number of sampling intervals over the sweep.
        #[serde(
            default = "default_orbit_samples",
            skip_serializing_if = "default_orbit_sampling"
        )]
        samples: usize,
        /// Sampling rule outside the keyed time range.
        #[serde(default, skip_serializing_if = "is_default")]
        extrapolation: TrackExtrapolation,
    },
}

/// The local TRS property driven by an oscillation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum OscillationChannel {
    /// Rotates around a local axis relative to the authored rotation.
    Rotate {
        /// Direction of the local rotation axis.
        axis: [f64; 3],
    },
    /// Adds an offset to the authored translation in parent space.
    Translate {
        /// Direction of the offset in parent space.
        axis: [f64; 3],
    },
    /// Modulates the authored scale along the nonzero components of a unit direction.
    Scale {
        /// Direction whose normalized components weight the scale modulation.
        axis: [f64; 3],
    },
}

fn default_max_step_deg() -> f64 {
    45.0
}

fn default_spin_step(step: &f64) -> bool {
    *step == default_max_step_deg()
}

fn default_samples_per_cycle() -> usize {
    16
}

fn default_oscillation_sampling(count: &usize) -> bool {
    *count == default_samples_per_cycle()
}

fn default_orbit_samples() -> usize {
    24
}

fn default_orbit_sampling(count: &usize) -> bool {
    *count == default_orbit_samples()
}
