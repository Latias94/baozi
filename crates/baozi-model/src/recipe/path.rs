//! Wire representation of paths used by recipe sweeps.

use serde::{Deserialize, Serialize};

use crate::builder::normalize_numbers;
use crate::math::Vec3D;
use crate::{ModelError, Path3D};

/// A sampled polyline or a curve sampled with the model build's resource limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PathSpec {
    /// A signed circular arc. Exactly one revolution produces a closed path.
    Arc {
        /// Center position in meters.
        center: Vec3D,
        /// Radius in meters.
        radius: f64,
        /// Axis normal to the arc's plane.
        normal: Vec3D,
        /// Direction to the start, projected onto the arc's plane.
        start_dir: Vec3D,
        /// Signed sweep angle in degrees.
        angle_deg: f64,
        /// Number of subdivisions along the arc.
        segments: u32,
        /// Preferred first profile axis, projected onto the initial normal plane.
        #[serde(default)]
        up_hint: Option<Vec3D>,
        /// Total profile rotation in degrees, distributed by path length.
        #[serde(default)]
        twist_deg: f64,
    },
    /// A cubic Bézier sampled at equal parameter intervals, including both endpoints.
    CubicBezier {
        /// Start position in meters.
        p0: Vec3D,
        /// First interior control point in meters.
        p1: Vec3D,
        /// Second interior control point in meters.
        p2: Vec3D,
        /// End position in meters.
        p3: Vec3D,
        /// Number of subdivisions along the curve.
        segments: u32,
        /// Preferred first profile axis, projected onto the initial normal plane.
        #[serde(default)]
        up_hint: Option<Vec3D>,
        /// Total profile rotation in degrees, distributed by path length.
        #[serde(default)]
        twist_deg: f64,
    },
    /// A uniform Catmull–Rom spline. Open endpoint tangents repeat the end controls.
    CatmullRom {
        /// Positions interpolated by the spline, in meters.
        control_points: Vec<Vec3D>,
        /// Whether to include a span from the last control to the first.
        #[serde(default)]
        closed: bool,
        /// Number of subdivisions in each span between controls.
        segments_per_span: u32,
        /// Preferred first profile axis, projected onto the initial normal plane.
        #[serde(default)]
        up_hint: Option<Vec3D>,
        /// Total profile rotation in degrees, distributed by path length.
        #[serde(default)]
        twist_deg: f64,
    },
    /// A polyline using the original untagged [`Path3D`] representation.
    #[serde(untagged)]
    Polyline(Path3D),
}

impl From<Path3D> for PathSpec {
    fn from(path: Path3D) -> Self {
        Self::Polyline(path)
    }
}

impl PathSpec {
    pub(crate) fn normalize_floats(&mut self) -> Result<(), ModelError> {
        match self {
            Self::Polyline(path) => normalize_numbers(
                path.points
                    .iter_mut()
                    .chain(&mut path.up_hint)
                    .flatten()
                    .chain([&mut path.twist_deg]),
            ),
            Self::Arc {
                center,
                radius,
                normal,
                start_dir,
                angle_deg,
                up_hint,
                twist_deg,
                ..
            } => normalize_numbers(
                [center, normal, start_dir]
                    .into_iter()
                    .chain(up_hint)
                    .flatten()
                    .chain([radius, angle_deg, twist_deg]),
            ),
            Self::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                up_hint,
                twist_deg,
                ..
            } => normalize_numbers(
                [p0, p1, p2, p3]
                    .into_iter()
                    .chain(up_hint)
                    .flatten()
                    .chain([twist_deg]),
            ),
            Self::CatmullRom {
                control_points,
                up_hint,
                twist_deg,
                ..
            } => normalize_numbers(
                control_points
                    .iter_mut()
                    .chain(up_hint)
                    .flatten()
                    .chain([twist_deg]),
            ),
        }
    }
}
