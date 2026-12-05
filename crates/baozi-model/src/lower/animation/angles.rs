use baozi_core::{AnimationChannel, AnimationInterpolation, EulerOrder, NodeId, Quat};

use super::{checked_steps, delivered_time, invalid_animation};
use crate::budget::overflow;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::lower::SceneLowerer;
use crate::math::{Vec3D, normalize};
use crate::recipe::{AnimationTrackDef, EulerOrderDef, TrackInterpolation};

impl SceneLowerer<'_> {
    pub(super) fn axis_angle_track(
        &mut self,
        node: NodeId,
        track: &AnimationTrackDef,
        axis: Vec3D,
        angles: &[f64],
    ) -> Result<AnimationChannel, ModelError> {
        let axis = unit_axis(axis)?;
        self.angle_track(
            node,
            track,
            angles.as_chunks::<1>().0,
            |[delta]| dyadic_steps(delta.abs() / 45.0),
            |[angle]| axis_rotation(axis, angle),
        )
    }

    pub(super) fn euler_track(
        &mut self,
        node: NodeId,
        track: &AnimationTrackDef,
        order: EulerOrderDef,
        angles: &[Vec3D],
    ) -> Result<AnimationChannel, ModelError> {
        let order = match order {
            EulerOrderDef::Xyz => EulerOrder::Xyz,
            EulerOrderDef::Xzy => EulerOrder::Xzy,
            EulerOrderDef::Yxz => EulerOrder::Yxz,
            EulerOrderDef::Yzx => EulerOrder::Yzx,
            EulerOrderDef::Zxy => EulerOrder::Zxy,
            EulerOrderDef::Zyx => EulerOrder::Zyx,
        };
        let rotation =
            |angles: Vec3D| order.to_quat(angles.map(|angle| (angle % 720.0).to_radians() as f32));
        if track.interpolation == TrackInterpolation::Step {
            return self.angle_track(node, track, angles, |_| Ok(1), rotation);
        }
        self.check_angle_samples(track, angles)?;
        let mut count = 0_usize;
        euler_grid(&track.timestamps, angles, self.control, |_, _| {
            count = count.checked_add(1).ok_or_else(overflow)?;
            if count > self.ledger.budget().max_procedural_keyframes {
                return Err(angle_key_limit());
            }
            self.ledger.charge_work(1)
        })?;
        let mut keys = self.keyframes(count)?;
        euler_grid(&track.timestamps, angles, self.control, |time, sample| {
            keys.push_rotation(time, rotation(sample))
        })?;
        Ok(keys.rotation_channel(node, AnimationInterpolation::Slerp))
    }

    fn angle_track<const N: usize>(
        &mut self,
        node: NodeId,
        track: &AnimationTrackDef,
        angles: &[[f64; N]],
        subdivisions: impl Fn([f64; N]) -> Result<usize, ModelError>,
        rotation: impl Fn([f64; N]) -> Quat,
    ) -> Result<AnimationChannel, ModelError> {
        self.check_angle_samples(track, angles)?;
        let step = track.interpolation == TrackInterpolation::Step;
        let segments = angles.windows(2).zip(track.timestamps.windows(2));
        let interval_steps = |deltas| if step { Ok(1) } else { subdivisions(deltas) };
        let mut count = 1_usize;
        for (pair, _) in segments.clone() {
            self.control.check()?;
            let steps = interval_steps(deltas(pair[0], pair[1]))?;
            count = count.checked_add(steps).ok_or_else(overflow)?;
            if count > self.ledger.budget().max_procedural_keyframes {
                return Err(angle_key_limit());
            }
        }
        let mut keys = self.keyframes(count)?;
        keys.push_rotation(track.timestamps[0], rotation(angles[0]))?;
        for (pair, times) in segments {
            let delta = deltas(pair[0], pair[1]);
            let steps = interval_steps(delta)?;
            for index in 1..=steps {
                self.control.check()?;
                let (time, sample) = if index == steps {
                    (times[1], pair[1])
                } else {
                    let fraction = index as f64 / steps as f64;
                    let time = (times[1] - times[0]).mul_add(fraction, times[0]);
                    let sample = std::array::from_fn(|lane| {
                        delta[lane].mul_add(fraction, pair[0][lane] % 720.0)
                    });
                    (time, sample)
                };
                keys.push_rotation(time, rotation(sample))?;
            }
        }
        let interpolation = if step {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Slerp
        };
        Ok(keys.rotation_channel(node, interpolation))
    }

    fn check_angle_samples<const N: usize>(
        &mut self,
        track: &AnimationTrackDef,
        angles: &[[f64; N]],
    ) -> Result<(), ModelError> {
        if angles.is_empty() || angles.len() != track.timestamps.len() {
            return Err(invalid_animation(
                "expected one angle sample per timestamp and at least one key",
            ));
        }
        self.ledger.charge_work(angles.len())?;
        let mut previous = f64::NEG_INFINITY;
        for (&time, row) in track.timestamps.iter().zip(angles) {
            self.control.check()?;
            if !time.is_finite() || time < 0.0 || time <= previous {
                return Err(invalid_animation(
                    "angle track timestamps must be finite, nonnegative and strictly increasing",
                ));
            }
            if !row.iter().all(|angle| angle.is_finite()) {
                return Err(invalid_animation("angle track values must be finite"));
            }
            previous = time;
        }
        Ok(())
    }
}

fn deltas<const N: usize>(first: [f64; N], last: [f64; N]) -> [f64; N] {
    std::array::from_fn(|lane| last[lane] - first[lane])
}

fn dyadic_steps(min_steps: f64) -> Result<usize, ModelError> {
    checked_steps(min_steps)?
        .checked_next_power_of_two()
        .ok_or_else(overflow)
}

fn angle_key_limit() -> ModelError {
    ModelError::new(
        ModelErrorKind::BudgetExceeded,
        "expanded angle track exceeds the procedural keyframe limit",
    )
}

fn euler_grid(
    times: &[f64],
    angles: &[Vec3D],
    control: CsgControl<'_>,
    mut emit: impl FnMut(f64, Vec3D) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    let mut start = delivered_time(times[0], None)?;
    emit(start, angles[0])?;
    let mut spans = times
        .windows(2)
        .zip(angles.windows(2))
        .map(|(times, angles)| EulerSpan::new([times[0], times[1]], [angles[0], angles[1]]))
        .peekable();
    let mut previous: Option<EulerSpan> = None;
    while let Some(span) = spans.next() {
        let end = delivered_time(span.times[1], Some(start))?;
        let [a, b] = span.times;
        if !span.travel.is_finite() {
            return Err(overflow());
        }
        // Preserve each authored knot's value. Bound the pose displacement from
        // moving the knot in time using both sides if rounding crosses the knot.
        let left = span.travel_over(start - a).max(
            previous
                .filter(|_| start < a)
                .map_or(0.0, |prev| prev.travel_over(start - a)),
        );
        let right = span.travel_over(end - b).max(
            spans
                .peek()
                .filter(|_| end > b)
                .map_or(0.0, |next| next.travel_over(end - b)),
        );
        let first = EulerKey {
            time: start,
            fraction: 0.0,
            timing_error: left,
        };
        let last = EulerKey {
            time: end,
            fraction: 1.0,
            timing_error: right,
        };
        span.expand(first, last, control, &mut emit)?;
        start = end;
        previous = Some(span);
    }
    Ok(())
}

struct EulerSpan {
    times: [f64; 2],
    angles: [Vec3D; 2],
    delta: Vec3D,
    travel: f64,
    curved: bool,
}

#[derive(Clone, Copy)]
struct EulerKey {
    time: f64,
    fraction: f64,
    timing_error: f64,
}

impl EulerSpan {
    fn new(times: [f64; 2], angles: [Vec3D; 2]) -> Self {
        let delta = deltas(angles[0], angles[1]);
        let travel = delta
            .into_iter()
            .map(|angle| angle.abs().to_radians())
            .sum();
        let curved = delta.iter().filter(|&&delta| delta != 0.0).count() > 1;
        Self {
            times,
            angles,
            delta,
            travel,
            curved,
        }
    }

    fn duration(&self) -> f64 {
        self.times[1] - self.times[0]
    }

    fn travel_over(&self, time_difference: f64) -> f64 {
        (time_difference.abs() / self.duration()) * self.travel
    }

    fn expand(
        &self,
        first: EulerKey,
        last: EulerKey,
        control: CsgControl<'_>,
        emit: &mut impl FnMut(f64, Vec3D) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        const MAX_ERROR_RAD: f64 = 0.001;
        // Allow for narrowing Euler angles, unit quaternions, and the SLERP factor.
        const ROUNDING_RAD: f64 = 32.0 * f32::EPSILON as f64;
        control.check()?;
        let timing = first.timing_error.max(last.timing_error) + ROUNDING_RAD;
        let invalid_grid = || {
            invalid_animation(
                "EulerDeg requires an f32 time grid that preserves authored endpoints within 0.001 rad",
            )
        };
        if timing >= MAX_ERROR_RAD {
            return Err(invalid_grid());
        }
        let travel = self.travel * (last.fraction - first.fraction);
        let (error, preferred) = if self.curved {
            // For angular travel a, the Euler and SLERP unit quaternion curves
            // each have second derivative bounded by (a/2)^2. Their deviations
            // from their common chord sum to at most a^2/16 in quaternion space.
            (4.0 * (travel * travel / 32.0).min(1.0).asin(), 0.05)
        } else {
            // With only one moving axis, the authored curve is a great-circle arc.
            let error = if travel < std::f64::consts::PI - ROUNDING_RAD {
                0.0
            } else {
                f64::INFINITY
            };
            (error, std::f64::consts::FRAC_PI_2)
        };
        let middle = f64::from(first.time.midpoint(last.time) as f32);
        let can_split = first.time < middle && middle < last.time;
        if timing + error <= MAX_ERROR_RAD && (travel <= preferred || !can_split) {
            let sample = if last.fraction == 1.0 {
                self.angles[1]
            } else {
                std::array::from_fn(|lane| {
                    self.delta[lane].mul_add(last.fraction, self.angles[0][lane] % 720.0)
                })
            };
            return emit(last.time, sample);
        }
        if !can_split {
            return Err(invalid_grid());
        }
        // Interior representable times lie strictly between the authored knots
        // because each end knot rounds to the nearest f32. Bisect on the delivered grid.
        let middle = EulerKey {
            time: middle,
            fraction: (middle - self.times[0]) / self.duration(),
            timing_error: 0.0,
        };
        self.expand(first, middle, control, emit)?;
        self.expand(middle, last, control, emit)
    }
}

pub(super) fn unit_axis(axis: Vec3D) -> Result<Vec3D, ModelError> {
    normalize(axis).ok_or_else(|| invalid_animation("animation axis must be finite and nonzero"))
}

pub(super) fn axis_rotation(axis: Vec3D, degrees: f64) -> Quat {
    let (sin, cos) = (0.5 * (degrees % 720.0).to_radians()).sin_cos();
    let [axis_x, axis_y, axis_z] = axis.map(|part| (part * sin) as f32);
    Quat::from_xyzw(axis_x, axis_y, axis_z, cos as f32)
}
