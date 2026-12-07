//! Sampled three-dimensional paths for swept profiles.

use serde::{Deserialize, Serialize};

use crate::budget::{ModelBudget, ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::math::{Vec3D, cross, dot, length, mul_scalar, normalize, sub};
use crate::recipe::PathSpec;
use crate::{ModelError, ModelErrorKind};

mod sampling;

pub(crate) const MIN_SEGMENT_LENGTH: f64 = 1e-12;

/// A polyline in meters, with an optional initial profile axis and total twist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Path3D {
    /// Sample positions. A closed path connects its last point directly to its first.
    pub points: Vec<Vec3D>,
    /// Whether to include the last-to-first segment.
    #[serde(default)]
    pub closed: bool,
    /// Preferred first sketch axis, projected onto the initial normal plane.
    #[serde(default)]
    pub up_hint: Option<Vec3D>,
    /// Total profile rotation in degrees, distributed by path length.
    #[serde(default)]
    pub twist_deg: f64,
}

fn invalid_path(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn check_segments(count: usize, ledger: &ModelLedger) -> Result<(), ModelError> {
    if count == 0 {
        return Err(invalid_path("a path needs at least one segment"));
    }
    ledger.check_segments(u32::try_from(count).map_err(|_| overflow())?)
}

/// Allocates a station buffer after the caller has billed it to the ledger.
pub(crate) fn station_buffer<T>(count: usize) -> Result<Vec<T>, ModelError> {
    let mut stations = Vec::new();
    stations.try_reserve_exact(count).map_err(|error| {
        ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("could not reserve path stations: {error}"),
        )
    })?;
    Ok(stations)
}

pub(crate) fn segment(a: Vec3D, b: Vec3D) -> Result<(Vec3D, f64), ModelError> {
    let chord = sub(b, a);
    let len = length(chord);
    if !len.is_finite() || len <= MIN_SEGMENT_LENGTH {
        return Err(invalid_path(
            "path segment must have finite length greater than 1e-12 meters",
        ));
    }
    Ok((mul_scalar(chord, len.recip()), len))
}

fn check_joint(incoming: Vec3D, outgoing: Vec3D) -> Result<(), ModelError> {
    let angle = length(cross(incoming, outgoing)).atan2(dot(incoming, outgoing));
    if angle >= 179.0_f64.to_radians() {
        return Err(invalid_path("path joint must turn less than 179 degrees"));
    }
    Ok(())
}

pub(crate) fn perpendicular(axis: Vec3D, hint: Vec3D) -> Result<Vec3D, ModelError> {
    let invalid =
        || invalid_path("frame hint must be finite, nonzero and independent of the path axis");
    let hint = normalize(hint).ok_or_else(invalid)?;
    let side = cross(axis, hint);
    if length(side) <= 32.0 * f64::EPSILON {
        return Err(invalid());
    }
    normalize(cross(side, axis)).ok_or_else(invalid)
}

impl Path3D {
    /// Creates an open or cyclic polyline subject to the default subdivision limit.
    /// Each joint must turn less than 179 degrees.
    pub fn polyline(points: Vec<Vec3D>, closed: bool) -> Result<Self, ModelError> {
        Self::from_stations(
            points,
            closed,
            &ModelLedger::new(&ModelBudget::default()),
            CsgControl::default(),
        )
    }

    fn from_stations(
        points: Vec<Vec3D>,
        closed: bool,
        ledger: &ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        if points.len() < 2 + usize::from(closed) {
            return Err(invalid_path("too few points for path"));
        }
        let q = points.len() - usize::from(!closed);
        check_segments(q, ledger)?;
        let first = segment(points[0], points[1])?.0;
        let mut previous = first;
        for i in 1..q {
            control.check()?;
            let next = segment(points[i], points[(i + 1) % points.len()])?.0;
            check_joint(previous, next)?;
            previous = next;
        }
        if closed {
            check_joint(previous, first)?;
        }
        Ok(Self {
            points,
            closed,
            up_hint: None,
            twist_deg: 0.0,
        })
    }

    /// Samples a signed circular arc about `normal`. A full revolution creates a closed path.
    pub fn arc(
        center: Vec3D,
        radius: f64,
        normal: Vec3D,
        start_dir: Vec3D,
        angle_deg: f64,
        segments: u32,
    ) -> Result<Self, ModelError> {
        let spec = PathSpec::Arc {
            center,
            radius,
            normal,
            start_dir,
            angle_deg,
            segments,
            up_hint: None,
            twist_deg: 0.0,
        };
        Ok(spec
            .sample(
                &mut ModelLedger::new(&ModelBudget::default()),
                CsgControl::default(),
            )?
            .into_owned())
    }

    /// Samples a cubic Bézier curve at equal parameter intervals, including both endpoints.
    pub fn cubic_bezier(
        p0: Vec3D,
        p1: Vec3D,
        p2: Vec3D,
        p3: Vec3D,
        segments: u32,
    ) -> Result<Self, ModelError> {
        let spec = PathSpec::CubicBezier {
            p0,
            p1,
            p2,
            p3,
            segments,
            up_hint: None,
            twist_deg: 0.0,
        };
        Ok(spec
            .sample(
                &mut ModelLedger::new(&ModelBudget::default()),
                CsgControl::default(),
            )?
            .into_owned())
    }

    /// Samples a uniform Catmull–Rom spline. Open endpoint tangents use repeated end controls.
    pub fn catmull_rom(
        control_points: &[Vec3D],
        closed: bool,
        segments_per_span: u32,
    ) -> Result<Self, ModelError> {
        sampling::catmull_rom(
            control_points,
            closed,
            segments_per_span,
            &mut ModelLedger::new(&ModelBudget::default()),
            CsgControl::default(),
        )
    }
}
