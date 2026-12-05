//! Sampled three-dimensional paths for swept profiles.

use serde::{Deserialize, Serialize};

use crate::budget::{ModelBudget, ModelLedger, overflow, product};
use crate::math::{Vec3D, add, cross, dot, is_finite, length, mul_scalar, normalize, sub};
use crate::{ModelError, ModelErrorKind};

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

fn check_segments(count: usize) -> Result<(), ModelError> {
    if count == 0 {
        return Err(invalid_path("a path needs at least one segment"));
    }
    ModelLedger::new(&ModelBudget::default())
        .check_segments(u32::try_from(count).map_err(|_| overflow())?)
}

pub(crate) fn segment(a: Vec3D, b: Vec3D) -> Result<(Vec3D, f64), ModelError> {
    let chord = sub(b, a);
    let len = length(chord);
    if !len.is_finite() || len <= 1e-12 {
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
        if points.len() < 2 + usize::from(closed) {
            return Err(invalid_path("too few points for path"));
        }
        let q = points.len() - usize::from(!closed);
        check_segments(q)?;
        let first = segment(points[0], points[1])?.0;
        let mut previous = first;
        for i in 1..q {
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
        check_segments(segments as usize)?;
        if !is_finite(center)
            || !radius.is_finite()
            || radius <= 0.0
            || !angle_deg.is_finite()
            || angle_deg == 0.0
        {
            return Err(invalid_path(
                "arc needs a finite center, positive radius and nonzero finite angle",
            ));
        }
        let axis = normalize(normal).ok_or_else(|| invalid_path("invalid arc normal"))?;
        let x = perpendicular(axis, start_dir)?;
        let y = cross(axis, x);
        let closed = angle_deg.abs() == 360.0;
        let points = (0..segments + u32::from(!closed))
            .map(|i| {
                let (s, c) =
                    (angle_deg.to_radians() * (f64::from(i) / f64::from(segments))).sin_cos();
                add(
                    center,
                    add(mul_scalar(x, radius * c), mul_scalar(y, radius * s)),
                )
            })
            .collect();
        Self::polyline(points, closed)
    }

    /// Samples a cubic Bézier curve at equal parameter intervals, including both endpoints.
    pub fn cubic_bezier(
        p0: Vec3D,
        p1: Vec3D,
        p2: Vec3D,
        p3: Vec3D,
        segments: u32,
    ) -> Result<Self, ModelError> {
        check_segments(segments as usize)?;
        if ![p0, p1, p2, p3].into_iter().all(is_finite) {
            return Err(invalid_path("non-finite Bézier control point"));
        }
        let points = (0..=segments)
            .map(|i| {
                let t = f64::from(i) / f64::from(segments);
                let lerp = |a, b| add(mul_scalar(a, 1.0 - t), mul_scalar(b, t));
                lerp(
                    lerp(lerp(p0, p1), lerp(p1, p2)),
                    lerp(lerp(p1, p2), lerp(p2, p3)),
                )
            })
            .collect();
        Self::polyline(points, false)
    }

    /// Samples a uniform Catmull–Rom spline. Open endpoint tangents use repeated end controls.
    pub fn catmull_rom(
        control_points: &[Vec3D],
        closed: bool,
        segments_per_span: u32,
    ) -> Result<Self, ModelError> {
        let n = control_points.len();
        if n < 2 + usize::from(closed) {
            return Err(invalid_path("too few Catmull–Rom controls"));
        }
        let spans = n - usize::from(!closed);
        let count = product(spans, segments_per_span as usize)?;
        check_segments(count)?;
        if !control_points.iter().copied().all(is_finite) {
            return Err(invalid_path("non-finite Catmull–Rom control point"));
        }
        let mut points = Vec::with_capacity(count + usize::from(!closed));
        for i in 0..spans {
            let prev = if closed {
                (i + n - 1) % n
            } else {
                i.saturating_sub(1)
            };
            let next = if closed {
                (i + 2) % n
            } else {
                (i + 2).min(n - 1)
            };
            let [a, b, c, d] = [prev, i, (i + 1) % n, next].map(|j| control_points[j]);
            for step in 0..segments_per_span {
                let t = f64::from(step) / f64::from(segments_per_span);
                let u = 1.0 - t;
                points.push(add(
                    add(
                        mul_scalar(b, u * u * (1.0 + 2.0 * t)),
                        mul_scalar(c, t * t * (3.0 - 2.0 * t)),
                    ),
                    add(
                        mul_scalar(sub(c, a), 0.5 * t * u * u),
                        mul_scalar(sub(d, b), -0.5 * t * t * u),
                    ),
                ));
            }
        }
        if !closed {
            points.push(control_points[n - 1]);
        }
        Self::polyline(points, closed)
    }
}
