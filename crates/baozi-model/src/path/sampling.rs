//! Budgeted sampling shared by eager constructors and recipe compilation.

use std::borrow::Cow;

use crate::ModelError;
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, cross, is_finite, mul_scalar, normalize, sub};
use crate::recipe::PathSpec;

use super::{Path3D, check_segments, invalid_path, perpendicular, station_buffer};

#[cfg(test)]
mod tests;

struct Sampling {
    segments: usize,
    stations: usize,
    closed: bool,
}

impl Sampling {
    fn new(segments: usize, closed: bool, ledger: &ModelLedger) -> Result<Self, ModelError> {
        check_segments(segments, ledger)?;
        let stations = segments
            .checked_add(usize::from(!closed))
            .ok_or_else(overflow)?;
        Ok(Self {
            segments,
            stations,
            closed,
        })
    }

    fn charge(&self, span_work: usize, ledger: &mut ModelLedger) -> Result<(), ModelError> {
        // One step per emitted station and per chord checked by polyline validation.
        let work = self
            .stations
            .checked_add(self.segments)
            .and_then(|count| count.checked_add(span_work))
            .ok_or_else(overflow)?;
        ledger.charge_work(work)?;
        ledger.charge_buffer(self.stations, size_of::<Vec3D>())
    }

    fn uniform(
        self,
        evaluate: impl Fn(f64) -> Vec3D,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Path3D, ModelError> {
        self.charge(0, ledger)?;
        control.check()?;
        let mut points = station_buffer(self.stations)?;
        for index in 0..self.stations {
            control.check()?;
            points.push(evaluate(index as f64 / self.segments as f64));
        }
        Path3D::from_stations(points, self.closed, ledger, control)
    }
}

impl PathSpec {
    /// Samples analytic curves with the caller's ledger and borrows an existing polyline.
    pub(crate) fn sample(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Cow<'_, Path3D>, ModelError> {
        control.check()?;
        let (mut path, up_hint, twist_deg) = match *self {
            Self::Arc {
                center,
                radius,
                normal,
                start_dir,
                angle_deg,
                segments,
                up_hint,
                twist_deg,
            } => {
                let sampling = Sampling::new(segments as usize, angle_deg.abs() == 360.0, ledger)?;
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
                let path = sampling.uniform(
                    |t| {
                        let (s, c) = (angle_deg.to_radians() * t).sin_cos();
                        add(
                            center,
                            add(mul_scalar(x, radius * c), mul_scalar(y, radius * s)),
                        )
                    },
                    ledger,
                    control,
                )?;
                (path, up_hint, twist_deg)
            }
            Self::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                segments,
                up_hint,
                twist_deg,
            } => {
                let sampling = Sampling::new(segments as usize, false, ledger)?;
                if ![p0, p1, p2, p3].into_iter().all(is_finite) {
                    return Err(invalid_path("non-finite Bézier control point"));
                }
                let path = sampling.uniform(
                    |t| {
                        let lerp = |a, b| add(mul_scalar(a, 1.0 - t), mul_scalar(b, t));
                        lerp(
                            lerp(lerp(p0, p1), lerp(p1, p2)),
                            lerp(lerp(p1, p2), lerp(p2, p3)),
                        )
                    },
                    ledger,
                    control,
                )?;
                (path, up_hint, twist_deg)
            }
            Self::CatmullRom {
                ref control_points,
                closed,
                segments_per_span,
                up_hint,
                twist_deg,
            } => (
                catmull_rom(control_points, closed, segments_per_span, ledger, control)?,
                up_hint,
                twist_deg,
            ),
            Self::Polyline3d {
                ref points,
                bend_radius_m,
                segments_per_bend,
                closed,
                up_hint,
                twist_deg,
            } => {
                let stations = crate::recipe::path::rounded_polyline_points(
                    points,
                    bend_radius_m,
                    segments_per_bend,
                    closed,
                    ledger,
                    control,
                )?;
                (
                    Path3D::from_stations(stations, closed, ledger, control)?,
                    up_hint,
                    twist_deg,
                )
            }
            Self::Polyline(ref path) => return Ok(Cow::Borrowed(path)),
        };
        path.up_hint = up_hint;
        path.twist_deg = twist_deg;
        Ok(Cow::Owned(path))
    }
}

pub(super) fn catmull_rom(
    control_points: &[Vec3D],
    closed: bool,
    segments_per_span: u32,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Path3D, ModelError> {
    control.check()?;
    let n = control_points.len();
    if n < 2 + usize::from(closed) {
        return Err(invalid_path("too few Catmull–Rom controls"));
    }
    let spans = n - usize::from(!closed);
    let sampling = Sampling::new(product(spans, segments_per_span as usize)?, closed, ledger)?;
    // Also bill validating each control and setting up each span.
    sampling.charge(n.checked_add(spans).ok_or_else(overflow)?, ledger)?;
    for &point in control_points {
        control.check()?;
        if !is_finite(point) {
            return Err(invalid_path("non-finite Catmull–Rom control point"));
        }
    }
    control.check()?;
    let mut points = station_buffer(sampling.stations)?;
    for i in 0..spans {
        let prev = if closed && i == 0 {
            n - 1
        } else {
            i.saturating_sub(1)
        };
        let next = (i + 1) % n;
        let after = if closed {
            (next + 1) % n
        } else {
            (next + 1).min(n - 1)
        };
        let [a, b, c, d] = [prev, i, next, after].map(|j| control_points[j]);
        for step in 0..segments_per_span {
            control.check()?;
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
    Path3D::from_stations(points, closed, ledger, control)
}
