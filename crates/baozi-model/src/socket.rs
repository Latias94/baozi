//! Named frames, affine socket placement, and bounding-box anchors.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, ModelErrorKind};
use crate::math::{
    IDENTITY, Mat4D, Vec3D, invert_affine, is_finite, mul, orthonormal_frame, transform_point,
    transform_vec,
};

/// Named local-space attachment point with up and forward axes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Socket {
    /// Name unique within the owning definition.
    pub name: String,
    /// Attachment origin in meters.
    pub origin: Vec3D,
    /// Preferred up direction.
    pub up: Vec3D,
    /// Preferred forward direction.
    pub forward: Vec3D,
}

impl Socket {
    /// Validates and orthonormalizes this socket's axes.
    pub fn frame(&self) -> Result<SocketFrame, ModelError> {
        SocketFrame::new(self.origin, self.up, self.forward).map_err(|err| err.at_node(&self.name))
    }

    /// Transforms the origin and axes, re-orthonormalizing with right-handed chirality.
    pub fn transform(&self, mat: &Mat4D) -> Result<Self, ModelError> {
        Ok(self.frame()?.transform(mat)?.to_socket(self.name.clone()))
    }
}

/// Built-in oriented frames at the center or a face center of a bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BuiltInAnchor {
    /// Center of the volume.
    Center,
    /// Center on the minimum Y plane.
    BottomCenter,
    /// Center on the maximum Y plane.
    TopCenter,
    /// Center on the minimum X plane.
    MinX,
    /// Center on the maximum X plane.
    MaxX,
    /// Center on the minimum Y plane.
    MinY,
    /// Center on the maximum Y plane.
    MaxY,
    /// Center on the minimum Z plane.
    MinZ,
    /// Center on the maximum Z plane.
    MaxZ,
}

/// Resolves either an authored named socket or an AABB anchor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum SocketRef {
    /// A socket declared in the definition.
    Named(String),
    /// An anchor derived from the current bounds.
    Anchor(BuiltInAnchor),
}

/// Orthonormal right-handed frame with a metric origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocketFrame {
    origin: Vec3D,
    axes: [Vec3D; 3],
}

impl SocketFrame {
    /// Constructs a frame from finite, independent up and forward directions.
    pub fn new(origin: Vec3D, up: Vec3D, forward: Vec3D) -> Result<Self, ModelError> {
        let axes = orthonormal_frame(up, forward)
            .filter(|_| is_finite(origin))
            .ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::InvalidSocket,
                    "socket needs a finite origin and nonzero, noncollinear axes",
                )
            })?;
        Ok(Self { origin, axes })
    }

    /// Returns the frame position.
    pub fn origin(&self) -> Vec3D {
        self.origin
    }

    /// Returns right, up and forward in that order.
    pub fn axes(&self) -> [Vec3D; 3] {
        self.axes
    }

    /// Builds the frame matrix with right, up and forward as columns.
    pub fn matrix(&self) -> Mat4D {
        let mut mat = IDENTITY;
        for (i, row) in mat.iter_mut().enumerate().take(3) {
            *row = [
                self.axes[0][i],
                self.axes[1][i],
                self.axes[2][i],
                self.origin[i],
            ];
        }
        mat
    }

    /// Applies an affine matrix, preserving transformed up and recomputing right from up and forward.
    pub fn transform(&self, mat: &Mat4D) -> Result<Self, ModelError> {
        invert_affine(mat)?;
        Self::new(
            transform_point(mat, self.origin),
            transform_vec(mat, self.axes[1]),
            transform_vec(mat, self.axes[2]),
        )
    }

    /// Returns this frame as a named socket.
    pub fn to_socket(&self, name: String) -> Socket {
        Socket {
            name,
            origin: self.origin,
            up: self.axes[1],
            forward: self.axes[2],
        }
    }
}

/// Returns the rigid placement taking the child frame onto the target frame.
pub fn align_child_to_target(child_socket: &SocketFrame, target_socket: &SocketFrame) -> Mat4D {
    let mut inverse = IDENTITY;
    for (i, row) in inverse.iter_mut().enumerate().take(3) {
        let axis = child_socket.axes[i];
        *row = [
            axis[0],
            axis[1],
            axis[2],
            -crate::math::dot(axis, child_socket.origin),
        ];
    }
    mul(&target_socket.matrix(), &inverse)
}

/// Double-precision axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb64 {
    /// Minimum on each Cartesian axis.
    pub min: Vec3D,
    /// Maximum on each Cartesian axis.
    pub max: Vec3D,
}

impl Aabb64 {
    /// Returns a point-sized box.
    pub fn from_point(point: Vec3D) -> Self {
        Self {
            min: point,
            max: point,
        }
    }

    /// Expands this box to enclose a point.
    pub fn expand(&mut self, point: Vec3D) {
        for (i, value) in point.into_iter().enumerate() {
            self.min[i] = self.min[i].min(value);
            self.max[i] = self.max[i].max(value);
        }
    }

    /// Returns the smallest box containing both inputs.
    pub fn union(&self, other: &Self) -> Self {
        let mut bounds = *self;
        bounds.expand(other.min);
        bounds.expand(other.max);
        bounds
    }

    /// Encloses all eight corners after affine transformation.
    pub fn transform(&self, mat: &Mat4D) -> Self {
        let mut bounds = Self::from_point(transform_point(mat, self.min));
        for corner in 1..8 {
            let point = std::array::from_fn(|i| {
                if corner & (1 << i) == 0 {
                    self.min[i]
                } else {
                    self.max[i]
                }
            });
            bounds.expand(transform_point(mat, point));
        }
        bounds
    }

    /// Returns the position of the requested bounds anchor.
    pub fn anchor_point(&self, anchor: BuiltInAnchor) -> Vec3D {
        let mut point = std::array::from_fn(|i| self.min[i].midpoint(self.max[i]));
        match anchor {
            BuiltInAnchor::Center => (),
            BuiltInAnchor::BottomCenter | BuiltInAnchor::MinY => point[1] = self.min[1],
            BuiltInAnchor::TopCenter | BuiltInAnchor::MaxY => point[1] = self.max[1],
            BuiltInAnchor::MinX => point[0] = self.min[0],
            BuiltInAnchor::MaxX => point[0] = self.max[0],
            BuiltInAnchor::MinZ => point[2] = self.min[2],
            BuiltInAnchor::MaxZ => point[2] = self.max[2],
        }
        point
    }

    /// Tests whether the boxes overlap by more than `eps` on every axis.
    pub fn overlaps_coarse(&self, other: &Self, eps: f64) -> bool {
        (0..3).all(|i| self.max[i].min(other.max[i]) - self.min[i].max(other.min[i]) > eps)
    }
}
