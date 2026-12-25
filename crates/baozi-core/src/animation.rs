use crate::{MeshInstanceId, MetadataMap, NodeId, Quat};

mod bezier;
mod euler;
mod pointer;

pub use bezier::{BezierLowerError, lower_bezier_to_cubic_spline};
pub use euler::{
    DEFAULT_EULER_MAX_CHORD_ERROR, DEFAULT_EULER_MAX_KEYS, EulerBakeConfig, EulerBakeError,
    LoweredEulerChannel, lower_euler_rotation_channel,
};
pub use pointer::{AnimationPointerValue, GltfAnimationPointer, GltfPointerHost};

/// A lightweight authored event or phase marker on an [`AnimationClip`] timeline.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AnimationMarker {
    /// Nonempty event or phase label (for example `"LeftFootDown"` or `"Footstep"`).
    pub name: String,
    /// Clip-relative trigger time in seconds. Must be finite and within `[0.0, clip.duration]`.
    pub time: f64,
    /// Optional nonnegative finite duration in seconds for range notifies (such as hitbox windows).
    /// `None` denotes an instantaneous event or phase sync marker.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub duration: Option<f64>,
    /// Application or source metadata attached to the marker.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

impl AnimationMarker {
    /// Creates an instantaneous marker with the given label and clip-relative time in seconds.
    pub fn new(name: impl Into<String>, time: f64) -> Self {
        Self {
            name: name.into(),
            time,
            ..Self::default()
        }
    }

    /// Sets the marker's optional duration in seconds.
    #[must_use]
    pub const fn with_duration(mut self, duration: f64) -> Self {
        self.duration = Some(duration);
        self
    }

    /// Sets the marker's metadata map.
    #[must_use]
    pub fn with_metadata(mut self, metadata: MetadataMap) -> Self {
        self.metadata = metadata;
        self
    }
}

/// An authored animation with a declared duration and its channels.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AnimationClip {
    /// Optional display name of the clip.
    pub name: Option<String>,
    /// Declared duration in seconds. Must be finite, nonnegative, and cover every key time.
    pub duration: f64,
    /// Ordered channels for the clip's animated properties.
    pub channels: Vec<AnimationChannel>,
    /// Lightweight event and phase markers on the clip's timeline.
    #[cfg_attr(feature = "serde", serde(default))]
    pub markers: Vec<AnimationMarker>,
    /// Application or source metadata attached to the clip.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
    /// Nonempty authored name unique among animations in the source glTF document.
    pub unique_source_name: Option<Box<str>>,
}

impl AnimationClip {
    /// Creates an unnamed clip with empty metadata and the given duration in seconds.
    /// The declared duration is stored as supplied, independently of the channel key times.
    pub fn new(duration: f64, channels: Vec<AnimationChannel>) -> Self {
        Self {
            duration,
            channels,
            ..Self::default()
        }
    }
}

/// Keyframes for one animation target.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AnimationChannel {
    /// Property driven by the samples in this channel.
    pub target: AnimationTarget,
    /// Sampling rule between consecutive keys.
    pub interpolation: AnimationInterpolation,
    /// Sampling rule outside the keyed time range.
    pub extrapolation: AnimationExtrapolation,
    /// Nonempty, strictly increasing key times in seconds within the clip's duration.
    pub timestamps: Vec<f64>,
    /// Key payloads in timestamp order, using the layout required by the target and interpolation.
    pub values: AnimationValues,
}

impl AnimationChannel {
    /// Creates a channel that clamps to the endpoint samples outside its key times.
    ///
    /// Timestamps are in seconds. The caller supplies the sample layout for the target
    /// and interpolation mode.
    pub fn new(
        target: AnimationTarget,
        interpolation: AnimationInterpolation,
        timestamps: Vec<f64>,
        values: AnimationValues,
    ) -> Self {
        Self {
            target,
            interpolation,
            extrapolation: AnimationExtrapolation::Clamp,
            timestamps,
            values,
        }
    }
}

/// The authored property animated by a channel.
/// Node targets require a node with an authored [`AuthoredTransform::Trs`](crate::AuthoredTransform::Trs).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AnimationTarget {
    /// The node's TRS translation in scene length units, stored as [`AnimationValues::Vec3`].
    NodeTranslation(NodeId),
    /// Node-local quaternion rotation, stored as [`AnimationValues::Quat`].
    NodeRotation(NodeId),
    /// Dimensionless node-local scale, stored as [`AnimationValues::Vec3`].
    NodeScale(NodeId),
    /// Node-local Euler angles in radians, stored as [`AnimationValues::Vec3`] in `[x, y, z]` order.
    NodeEulerRotation {
        /// Node receiving the rotation.
        node: NodeId,
        /// Order in which the local-axis rotations are composed.
        order: EulerOrder,
    },
    /// All morph weights of an instance, stored as [`AnimationValues::MorphWeights`].
    MeshInstanceMorphWeights(MeshInstanceId),
    /// One morph weight of an instance, stored as [`AnimationValues::Scalar`].
    SparseMorphWeight {
        /// Instance whose mesh defines the target list.
        instance: MeshInstanceId,
        /// Zero-based index in the mesh's morph target list.
        target_index: u32,
    },
    /// A property identified by a nonempty source or application pointer string.
    /// Supported glTF pointers use current scene IDs and can be parsed with
    /// [`GltfAnimationPointer::parse`]. Their host and sample type are validated, and scene
    /// composition remaps their host IDs. Other strings remain opaque to the core scene model.
    Pointer(String),
}

/// Order of intrinsic rotations about the local axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EulerOrder {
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

impl EulerOrder {
    /// Composes the local-axis rotations using angles in radians indexed as `[x, y, z]`.
    ///
    /// The quaternion factors follow the listed order. For example, `Xyz` is
    /// `qx * qy * qz`. All intermediate calculations use `f64`.
    pub fn to_quat(self, angles_radians: [f32; 3]) -> Quat {
        let [(sx, cx), (sy, cy), (sz, cz)] =
            angles_radians.map(|angle| (0.5 * f64::from(angle)).sin_cos());
        let x = [sx, 0.0, 0.0, cx];
        let y = [0.0, sy, 0.0, cy];
        let z = [0.0, 0.0, sz, cz];
        let [first, second, third] = match self {
            Self::Xyz => [x, y, z],
            Self::Xzy => [x, z, y],
            Self::Yxz => [y, x, z],
            Self::Yzx => [y, z, x],
            Self::Zxy => [z, x, y],
            Self::Zyx => [z, y, x],
        };
        let multiply = |[ax, ay, az, aw]: [f64; 4], [bx, by, bz, bw]: [f64; 4]| {
            [
                aw * bx + ax * bw + ay * bz - az * by,
                aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw,
                aw * bw - ax * bx - ay * by - az * bz,
            ]
        };
        Quat::from_array(multiply(multiply(first, second), third).map(|part| part as f32))
    }
}

/// Sampling between adjacent key times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AnimationInterpolation {
    /// Holds a key's value until the next key.
    Step,
    /// Interpolates linearly between key values.
    Linear,
    /// Uses spherical interpolation between quaternion keys.
    Slerp,
    /// Each key stores an in tangent, sample value, and out tangent, in glTF order.
    /// The tangents are derivatives with respect to time in seconds.
    CubicSpline,
    /// Each key stores an incoming control value, sample value, and outgoing control value.
    Bezier,
}

/// Sampling outside the channel's key times.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AnimationExtrapolation {
    /// Use the nearest endpoint sample.
    #[default]
    Clamp,
    /// Use the target's authored base value.
    SourceDefault,
    /// Extend the curve linearly beyond its endpoints.
    Linear,
    /// Repeat the channel over its keyed time range.
    Repeat,
    /// Alternate forward and backward playback over the channel's keyed time range.
    PingPong,
}

/// Samples and any tangents or control values stored by a channel.
/// Step, linear, and spherical interpolation store one value per key. Cubic spline
/// and Bézier store three values per key in incoming, key value, outgoing order.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AnimationValues {
    /// Scalar values, such as an individual morph weight.
    Scalar(Vec<f32>),
    /// Two-component values in `[x, y]` order.
    Vec2(Vec<[f32; 2]>),
    /// Three-component values in `[x, y, z]` order.
    Vec3(Vec<[f32; 3]>),
    /// Four-component values in `[x, y, z, w]` order.
    Vec4(Vec<[f32; 4]>),
    /// Quaternion samples in `[x, y, z, w]` order with component derivatives for cubic spline tangents.
    Quat(Vec<[f32; 4]>),
    /// Consecutive groups of `target_count` scalars, one group per sample, tangent, or control value.
    MorphWeights {
        /// Positive number of weights in each group. For a mesh instance target, this is the
        /// mesh's morph target count.
        target_count: usize,
        /// Flat payload with each group's weights in mesh target order.
        values: Vec<f32>,
    },
    /// Boolean values for a pointer channel with [`AnimationInterpolation::Step`].
    Bool(Vec<bool>),
}
