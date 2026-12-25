use crate::{
    CameraId, KinematicJoint, LightId, Mat4, MeshInstanceId, MetadataMap, NodeId, Quat,
    RigidBodyPhysics, Vec3,
};

/// A hierarchy entry with an authored local transform and scene entity attachments.
///
/// Insert nodes with [`Scene::add_root_node`](crate::Scene::add_root_node) or
/// [`Scene::add_child_node`](crate::Scene::add_child_node) to set the hierarchy links.
///
/// # Examples
///
/// Set a child node's local translation and find its origin in scene coordinates.
///
/// ```
/// use baozi_core::{AuthoredTransform, Node, Quat, Scene, Vec3};
///
/// let mut scene = Scene::new();
/// let root = scene.add_root_node(Node::new());
/// let mut node = Node::new();
/// node.transform = AuthoredTransform::Trs {
///     translation: Vec3::new(0.0, 2.0, 0.0),
///     rotation: Quat::IDENTITY,
///     scale: Vec3::ONE,
/// };
/// let child = scene.add_child_node(root, node)?;
/// let worlds = scene.compute_world_transforms();
/// assert_eq!(worlds[child].transform_point3(Vec3::ZERO), Vec3::new(0.0, 2.0, 0.0));
/// # Ok::<(), baozi_core::ValidationError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Node {
    /// Optional display name. Hierarchy links use IDs.
    pub name: Option<String>,
    /// Parent node, or `None` for a node listed in the scene's roots.
    pub parent: Option<NodeId>,
    /// Child nodes in authored order. Each child points back to this node as its parent.
    pub children: Vec<NodeId>,
    /// Transform from this node's local coordinates to its parent's, or to scene space for a root.
    pub transform: AuthoredTransform,
    /// Double-precision local transform, when available. Use [`Self::set_transform_f64`] to
    /// update both representations, or clear this field when replacing `transform` directly.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub transform_f64: Option<AuthoredTransform64>,
    /// Identifies a placement authored without a geometry source. Robotics exporters can
    /// fold its frame into its children when the node has no physics or mesh bindings.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_false"))]
    pub transform_pivot: bool,
    /// Identifies a named, massless reference frame, such as a tool center point.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_false"))]
    pub is_site: bool,
    /// Mesh instances owned by this node. Each instance points back to this node.
    pub mesh_instances: Vec<MeshInstanceId>,
    /// Cameras placed by this node. A camera ID may appear once here and on other nodes.
    pub cameras: Vec<CameraId>,
    /// Lights placed by this node. A light ID may appear once here and on other nodes.
    pub lights: Vec<LightId>,
    /// Application or source metadata attached to the node.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
    /// Authored visibility of visual attachments. An invisible ancestor also hides this node.
    /// Cameras, transforms, and joint deformation are independent of visibility.
    #[cfg_attr(feature = "serde", serde(default = "default_node_visible"))]
    pub visible: bool,
    /// Mass properties in this node's local frame.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub rigid_body: Option<RigidBodyPhysics>,
    /// Kinematic joint connecting this node to its parent link.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub joint: Option<KinematicJoint>,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            name: None,
            parent: None,
            children: Vec::new(),
            transform: AuthoredTransform::default(),
            transform_f64: None,
            transform_pivot: false,
            is_site: false,
            mesh_instances: Vec::new(),
            cameras: Vec::new(),
            lights: Vec::new(),
            metadata: MetadataMap::new(),
            source_index: None,
            visible: true,
            rigid_body: None,
            joint: None,
        }
    }
}

#[cfg(feature = "serde")]
fn default_node_visible() -> bool {
    true
}

impl Node {
    /// Creates a detached node with an identity transform and no attachments.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the authored double-precision transform and its single-precision projection.
    pub fn set_transform_f64(&mut self, exact: AuthoredTransform64) {
        self.transform = exact.to_f32();
        self.transform_f64 = Some(exact);
    }

    /// Returns the exact double-precision local transform if present and still consistent with
    /// [`Self::transform`], or `None` when [`Self::transform`] was modified directly.
    pub fn exact_transform_f64(&self) -> Option<AuthoredTransform64> {
        self.transform_f64
            .filter(|exact| exact.to_f32() == self.transform)
    }

    /// Returns the exact local transform when it still matches `self.transform`, or widens the
    /// single-precision authoring if `self.transform` was modified directly.
    pub fn local_transform_f64(&self) -> AuthoredTransform64 {
        self.exact_transform_f64()
            .unwrap_or_else(|| self.transform.into())
    }
}

#[cfg(feature = "serde")]
fn is_false(value: &bool) -> bool {
    !value
}

/// A local transform with its original representation preserved for animation and export.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AuthoredTransform {
    /// Separate translation, quaternion rotation, and scale, composed as `T * R * S`.
    Trs {
        /// Offset along the parent frame's axes, in scene length units.
        translation: Vec3,
        /// Finite, nonzero quaternion in XYZW order. Matrix conversion uses its unit rotation.
        rotation: Quat,
        /// Dimensionless scale along each local axis, applied before rotation.
        scale: Vec3,
    },
    /// A column-major affine matrix with bottom row `[0, 0, 0, 1]`.
    Matrix(Mat4),
}

impl AuthoredTransform {
    /// Identity TRS with zero translation, identity rotation, and unit scale.
    pub const IDENTITY: Self = Self::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    /// Returns the authored matrix or composes the TRS as in [`Mat4::from_trs`].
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

    /// Extracts `(translation, unit_rotation, scale)` when the transform is already TRS or a
    /// shear-free affine matrix (`Mat4::is_trs_decomposable`).
    ///
    /// Returns `None` for non-finite components, zero quaternions, non-affine matrices, or
    /// matrices containing shear.
    pub fn try_to_trs(self) -> Option<(Vec3, Quat, Vec3)> {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => (translation.is_finite() && scale.is_finite())
                .then(|| Some((translation, rotation.normalize()?, scale)))
                .flatten(),
            Self::Matrix(matrix) => matrix.decompose_trs(),
        }
    }

    /// Extracts `(translation, unit_rotation, scale)`, removing any matrix shear via
    /// Gram-Schmidt orthogonalization in `f64`.
    ///
    /// Returns `None` for non-finite components, zero quaternions, non-affine matrices, or
    /// scale overflow.
    pub fn decompose_trs_lossy(self) -> Option<(Vec3, Quat, Vec3)> {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => (translation.is_finite() && scale.is_finite())
                .then(|| Some((translation, rotation.normalize()?, scale)))
                .flatten(),
            Self::Matrix(matrix) => matrix.decompose_trs_lossy(),
        }
    }

    /// Checks for finite TRS components and a nonzero quaternion, or a finite affine matrix.
    /// Finite singular transforms, including zero scale, are valid.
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

/// A double-precision local transform with its authored representation preserved.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AuthoredTransform64 {
    /// Separate translation, quaternion rotation, and scale, composed as `T * R * S`.
    Trs {
        /// Offset along the parent frame's axes, in scene length units.
        translation: [f64; 3],
        /// Finite, nonzero quaternion in XYZW order. Matrix conversion uses its unit rotation.
        rotation: [f64; 4],
        /// Dimensionless scale along each local axis, applied before rotation.
        scale: [f64; 3],
    },
    /// A column-major affine matrix with bottom row `[0, 0, 0, 1]`.
    Matrix([[f64; 4]; 4]),
}

pub(crate) const IDENTITY_F64: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

impl AuthoredTransform64 {
    /// Identity TRS with zero translation, identity rotation, and unit scale.
    pub const IDENTITY: Self = Self::Trs {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    /// Checks for finite TRS components and a nonzero quaternion, or a finite affine matrix.
    /// Finite singular transforms, including zero scale, are valid.
    pub fn is_valid(self) -> bool {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => {
                translation
                    .into_iter()
                    .chain(rotation)
                    .chain(scale)
                    .all(f64::is_finite)
                    && rotation.into_iter().any(|value| value != 0.0)
            }
            Self::Matrix(columns) => {
                columns.into_iter().flatten().all(f64::is_finite)
                    && columns.map(|column| column[3]) == IDENTITY_F64[3]
            }
        }
    }

    /// Returns the authored matrix or composes the TRS into a column-major affine matrix.
    pub fn to_matrix_f64(self) -> [[f64; 4]; 4] {
        let (translation, rotation, scale) = match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => (translation, rotation, scale),
            Self::Matrix(columns) => return columns,
        };
        let [x, y, z, w] = scaled_rotation(rotation).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let factor = 2.0 / (x * x + y * y + z * z + w * w);
        let [sx, sy, sz] = scale;
        let [tx, ty, tz] = translation;
        [
            [
                (1.0 - factor * (y * y + z * z)) * sx,
                factor * (x * y + z * w) * sx,
                factor * (x * z - y * w) * sx,
                0.0,
            ],
            [
                factor * (x * y - z * w) * sy,
                (1.0 - factor * (x * x + z * z)) * sy,
                factor * (y * z + x * w) * sy,
                0.0,
            ],
            [
                factor * (x * z + y * w) * sz,
                factor * (y * z - x * w) * sz,
                (1.0 - factor * (x * x + y * y)) * sz,
                0.0,
            ],
            [tx, ty, tz, 1.0],
        ]
    }

    /// Composes a child transform under this parent and returns their affine matrix.
    pub fn compose(self, child: Self) -> Self {
        Self::Matrix(crate::scene::compose_affine_f64(
            self.to_matrix_f64(),
            child.to_matrix_f64(),
        ))
    }

    /// Extracts double-precision `(translation, unit_rotation_xyzw, scale)` when the transform
    /// is already TRS or a shear-free affine matrix.
    pub fn try_to_trs(self) -> Option<([f64; 3], [f64; 4], [f64; 3])> {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => (translation.into_iter().all(f64::is_finite)
                && scale.into_iter().all(f64::is_finite))
            .then(|| Some((translation, unit_rotation(rotation)?, scale)))
            .flatten(),
            Self::Matrix(columns) => crate::math::decompose_affine_f64(columns, false),
        }
    }

    /// Extracts double-precision `(translation, unit_rotation_xyzw, scale)`, removing any matrix
    /// shear via Gram-Schmidt orthogonalization.
    pub fn decompose_trs_lossy(self) -> Option<([f64; 3], [f64; 4], [f64; 3])> {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => (translation.into_iter().all(f64::is_finite)
                && scale.into_iter().all(f64::is_finite))
            .then(|| Some((translation, unit_rotation(rotation)?, scale)))
            .flatten(),
            Self::Matrix(columns) => crate::math::decompose_affine_f64(columns, true),
        }
    }

    /// Narrows the authored components for single-precision consumers.
    /// Validation can reject components outside the finite `f32` range.
    pub fn to_f32(self) -> AuthoredTransform {
        match self {
            Self::Trs {
                translation,
                rotation,
                scale,
            } => {
                let mut narrow_rotation = Quat::from_array(rotation.map(|v| v as f32));
                if !narrow_rotation.is_admissible_rotation()
                    && let Some(unit) = unit_rotation(rotation)
                {
                    narrow_rotation = Quat::from_array(unit.map(|v| v as f32));
                }
                AuthoredTransform::Trs {
                    translation: Vec3::from_array(translation.map(|v| v as f32)),
                    rotation: narrow_rotation,
                    scale: Vec3::from_array(scale.map(|v| v as f32)),
                }
            }
            Self::Matrix(columns) => AuthoredTransform::Matrix(Mat4::from_cols_array_2d(
                columns.map(|column| column.map(|v| v as f32)),
            )),
        }
    }
}

impl From<AuthoredTransform> for AuthoredTransform64 {
    fn from(transform: AuthoredTransform) -> Self {
        match transform {
            AuthoredTransform::Trs {
                translation,
                rotation,
                scale,
            } => Self::Trs {
                translation: translation.to_array().map(f64::from),
                rotation: rotation.to_array().map(f64::from),
                scale: scale.to_array().map(f64::from),
            },
            AuthoredTransform::Matrix(matrix) => {
                Self::Matrix(matrix.columns.map(|c| c.map(f64::from)))
            }
        }
    }
}

fn unit_rotation(rotation: [f64; 4]) -> Option<[f64; 4]> {
    let scaled = scaled_rotation(rotation)?;
    let length = scaled
        .into_iter()
        .map(|lane| lane * lane)
        .sum::<f64>()
        .sqrt();
    Some(scaled.map(|lane| lane / length))
}

fn scaled_rotation(rotation: [f64; 4]) -> Option<[f64; 4]> {
    if !rotation.into_iter().all(f64::is_finite) {
        return None;
    }
    let peak = rotation.into_iter().map(f64::abs).fold(0.0, f64::max);
    if peak == 0.0 {
        return None;
    }
    Some(rotation.map(|lane| lane / peak))
}
