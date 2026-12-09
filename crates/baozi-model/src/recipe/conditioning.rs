use serde::{Deserialize, Serialize};

use super::default_true;
use crate::error::{ModelError, ModelErrorKind};

/// One host-provided cleanup step in an external scene's source space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum ExternalCleanupStep {
    /// Triangulates, removes degenerate faces and invalid data, and refreshes bounds.
    RemoveDegenerates {},
    /// Joins equivalent vertices while preserving authored discontinuities.
    WeldVertices {},
    /// Corrects the winding and normals of reliably classified closed shells.
    FixInfacingNormals {},
    /// Reduces triangle counts with a relative or absolute per-primitive target.
    Simplify {
        /// Fraction of triangles to retain, greater than zero and at most one.
        #[serde(default)]
        target_ratio: Option<f64>,
        /// Positive triangle target, used in place of `target_ratio`.
        #[serde(default)]
        target_triangles: Option<u32>,
        /// Nonnegative error limit in source mesh-local units, representable in `f32`.
        #[serde(default)]
        max_error: Option<f64>,
        /// Preserves open boundary edges.
        #[serde(default = "default_true")]
        lock_boundaries: bool,
        /// Preserves attribute and material seams.
        #[serde(default = "default_true")]
        lock_seams: bool,
    },
    /// Generates normals and optionally regenerates tangents for normal mapping.
    RecomputeNormals {
        /// Smoothing angle in degrees. Omission uses 45 degrees and zero selects flat normals.
        #[serde(default)]
        smooth_angle_deg: Option<f64>,
        /// Replaces normals already present on the primitive.
        #[serde(default)]
        overwrite_existing: bool,
        /// Regenerates tangents using the UV set bound by the material's normal texture.
        #[serde(default)]
        recompute_tangents: bool,
    },
}

/// Shape of a collision proxy enclosing the evaluated source geometry.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum CollisionProxyKind {
    /// Axis-aligned box with the exact expanded bounds.
    #[default]
    Box,
    /// Y-aligned capsule enclosing all corners of the expanded bounds.
    Capsule,
    /// Convex enclosure of the source vertices.
    ConvexHull {
        /// Optional vertex limit, at least four. Any simplification stays conservative.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_vertices: Option<u32>,
    },
    /// Convex enclosures of recursively split regions of a closed solid.
    ConvexDecomposition {
        /// Maximum number of hulls (`1..=32`, defaults to 4).
        #[serde(default = "default_decomposition_max_hulls")]
        max_hulls: u32,
        /// Positive relative hull volume excess at which splitting stops. Defaults to `0.02`.
        #[serde(default = "default_decomposition_max_concavity")]
        max_concavity: f64,
        /// Plane sampling resolution (`4..=32`, defaults to 8).
        #[serde(default = "default_decomposition_resolution")]
        resolution: u32,
    },
}

impl CollisionProxyKind {
    pub(crate) fn validate(self) -> Result<(), ModelError> {
        let message = match self {
            Self::ConvexHull {
                max_vertices: Some(limit),
            } if limit < 4 => "convex_hull max_vertices must be at least 4",
            Self::ConvexDecomposition {
                max_hulls,
                max_concavity,
                resolution,
            } if !(1..=32).contains(&max_hulls)
                || !(4..=32).contains(&resolution)
                || !max_concavity.is_finite()
                || max_concavity <= 0.0 =>
            {
                "convex_decomposition requires max_hulls in 1..=32, resolution in 4..=32, and finite positive max_concavity"
            }
            _ => return Ok(()),
        };
        Err(ModelError::new(ModelErrorKind::InvalidRecipe, message))
    }
}

pub(super) const fn default_decomposition_max_hulls() -> u32 {
    4
}

pub(super) const fn default_decomposition_max_concavity() -> f64 {
    0.02
}

pub(super) const fn default_decomposition_resolution() -> u32 {
    8
}

pub(super) fn default_proxy_segments() -> u32 {
    16
}
