use serde::{Deserialize, Serialize};

use super::default_true;

/// One host-provided cleanup step in an external scene's source space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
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
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollisionProxyKind {
    /// Axis-aligned box with the exact expanded bounds.
    #[default]
    Box,
    /// Y-aligned capsule enclosing all corners of the expanded bounds.
    Capsule,
}

pub(super) fn default_proxy_segments() -> u32 {
    16
}
