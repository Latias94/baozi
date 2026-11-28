use crate::{MeshInstanceId, MetadataMap, NodeId, Quat};

/// An authored animation with a declared duration and its channels.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AnimationClip {
    pub name: Option<String>,
    /// Clip duration in seconds.
    pub duration: f64,
    pub channels: Vec<AnimationChannel>,
    pub metadata: MetadataMap,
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
    pub target: AnimationTarget,
    pub interpolation: AnimationInterpolation,
    pub extrapolation: AnimationExtrapolation,
    /// Key times in seconds.
    pub timestamps: Vec<f64>,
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
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AnimationTarget {
    NodeTranslation(NodeId),
    NodeRotation(NodeId),
    NodeScale(NodeId),
    /// Angles are stored in radians as `[x, y, z]`.
    NodeEulerRotation {
        node: NodeId,
        order: EulerOrder,
    },
    MeshInstanceMorphWeights(MeshInstanceId),
    SparseMorphWeight {
        instance: MeshInstanceId,
        target_index: u32,
    },
    Pointer(String),
}

/// Order of intrinsic rotations about the local axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum EulerOrder {
    Xyz,
    Xzy,
    Yxz,
    Yzx,
    Zxy,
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
    Step,
    Linear,
    Slerp,
    /// Each key stores an in tangent, sample value, and out tangent, in glTF order.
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
    Linear,
    Repeat,
}

/// Samples and any tangents or control values stored by a channel.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AnimationValues {
    Scalar(Vec<f32>),
    Vec2(Vec<[f32; 2]>),
    Vec3(Vec<[f32; 3]>),
    Vec4(Vec<[f32; 4]>),
    /// Quaternion samples in `[x, y, z, w]` order with component derivatives for cubic tangents.
    Quat(Vec<[f32; 4]>),
    /// Consecutive groups of `target_count` scalars, one group per sample or cubic tangent.
    MorphWeights {
        target_count: usize,
        values: Vec<f32>,
    },
}
