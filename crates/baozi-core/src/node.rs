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
