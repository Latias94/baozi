use crate::{CameraId, LightId, Mat4, MeshInstanceId, MetadataMap, NodeId, Quat, Vec3};

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Node {
    pub name: Option<String>,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub transform: AuthoredTransform,
    pub mesh_instances: Vec<MeshInstanceId>,
    pub cameras: Vec<CameraId>,
    pub lights: Vec<LightId>,
    pub metadata: MetadataMap,
}

impl Node {
    /// Creates a detached node with an identity transform and no attachments.
    pub fn new() -> Self {
        Self::default()
    }
}

/// A local transform with its original representation preserved for animation and export.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AuthoredTransform {
    Trs {
        translation: Vec3,
        rotation: Quat,
        scale: Vec3,
    },
    Matrix(Mat4),
}

impl AuthoredTransform {
    pub const IDENTITY: Self = Self::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn to_matrix(self) -> Mat4 {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => Mat4::from_trs(translation, rotation, scale),
            Self::Matrix(matrix) => matrix,
        }
    }

    /// Checks for finite TRS components and a nonzero quaternion, or a finite affine matrix.
    pub fn is_valid(self) -> bool {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => translation.is_finite() && rotation.is_admissible_rotation() && scale.is_finite(),
            Self::Matrix(matrix) => matrix.is_finite() && matrix.is_affine(),
        }
    }
}

impl Default for AuthoredTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}
