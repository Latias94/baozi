use std::f64::consts::FRAC_PI_2;

use crate::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, EulerOrder,
};

/// Default maximum quaternion chord error when resampling multi-axis or cubic Euler curves.
pub const DEFAULT_EULER_MAX_CHORD_ERROR: f64 = 1e-3;
/// Default cap on output keys produced when baking a single Euler rotation channel.
pub const DEFAULT_EULER_MAX_KEYS: usize = 1 << 20;

/// Configuration for lowering [`AnimationTarget::NodeEulerRotation`] channels to quaternions.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct EulerBakeConfig {
    /// Positive maximum quaternion chord error for multi-axis or cubic intervals.
    pub max_chord_error: f64,
    /// Positive upper bound on total output keys emitted for one channel.
    pub max_keys_per_channel: usize,
}

impl Default for EulerBakeConfig {
    fn default() -> Self {
        Self {
            max_chord_error: DEFAULT_EULER_MAX_CHORD_ERROR,
            max_keys_per_channel: DEFAULT_EULER_MAX_KEYS,
        }
    }
}

/// Result of lowering a [`AnimationTarget::NodeEulerRotation`] channel to a quaternion channel.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct LoweredEulerChannel {
    /// Converted [`AnimationTarget::NodeRotation`] channel with unit, hemisphere-aligned samples.
    pub channel: AnimationChannel,
    /// Whether the Euler path deviated from a single great circle and required resampling.
    pub approximated: bool,
}

/// Errors returned by [`lower_euler_rotation_channel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EulerBakeError {
    /// Configuration parameters are invalid.
    InvalidConfig,
    /// Input key count or sample payload does not match the interpolation stride.
    InvalidKeyCount,
    /// Input timestamps are non-finite or not strictly increasing.
    InvalidTimestamps,
    /// Input Euler angles or tangents contain non-finite values.
    NonFiniteSample,
    /// Output key budget or allocation limit exceeded.
    KeyBudgetExceeded,
    /// Resampled timestamps collided at `f64` precision.
    TimestampCollision,
    /// Operation was cancelled via caller callback.
    Cancelled,
}

impl std::fmt::Display for EulerBakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig => f.write_str("invalid Euler bake configuration"),
            Self::InvalidKeyCount => f.write_str("invalid Euler key count"),
            Self::InvalidTimestamps => {
                f.write_str("Euler input times must be finite and strictly increasing")
            }
            Self::NonFiniteSample => f.write_str("Euler rotation samples must be finite"),
            Self::KeyBudgetExceeded => {
                f.write_str("resampled Euler rotation exceeds the output key capacity")
            }
            Self::TimestampCollision => {
                f.write_str("resampled Euler times collide at f64 precision")
            }
            Self::Cancelled => f.write_str("Euler baking cancelled"),
        }
    }
}

impl std::error::Error for EulerBakeError {}

/// Lowers a `Step`, `Linear`, `CubicSpline`, or `Bezier` [`AnimationTarget::NodeEulerRotation`]
/// channel into a unit, hemisphere-aligned [`AnimationTarget::NodeRotation`] channel.
///
/// Returns `Ok(None)` when `channel` does not target `NodeEulerRotation` or uses an unsupported
/// interpolation mode.
pub fn lower_euler_rotation_channel(
    channel: &AnimationChannel,
    config: EulerBakeConfig,
    mut check_cancelled: impl FnMut() -> bool,
) -> Result<Option<LoweredEulerChannel>, EulerBakeError> {
    let (AnimationTarget::NodeEulerRotation { node, order }, AnimationValues::Vec3(samples)) =
        (&channel.target, &channel.values)
    else {
        return Ok(None);
    };
    if !config.max_chord_error.is_finite()
        || config.max_chord_error <= 0.0
        || config.max_keys_per_channel == 0
    {
        return Err(EulerBakeError::InvalidConfig);
    }
    let stride = match channel.interpolation {
        AnimationInterpolation::Step | AnimationInterpolation::Linear => 1,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3,
        _ => return Ok(None),
    };
    let keys = channel.timestamps.len();
    if keys == 0 || keys.checked_mul(stride) != Some(samples.len()) {
        return Err(EulerBakeError::InvalidKeyCount);
    }
    let mut prev_time = f64::NEG_INFINITY;
    for &time in &channel.timestamps {
        if check_cancelled() {
            return Err(EulerBakeError::Cancelled);
        }
        if !time.is_finite() || time <= prev_time {
            return Err(EulerBakeError::InvalidTimestamps);
        }
        prev_time = time;
    }
    for row in samples {
        if check_cancelled() {
            return Err(EulerBakeError::Cancelled);
        }
        if !row.iter().all(|v| v.is_finite()) {
            return Err(EulerBakeError::NonFiniteSample);
        }
    }

    let step_mode = channel.interpolation == AnimationInterpolation::Step;
    let mut interval_steps = Vec::new();
    interval_steps
        .try_reserve_exact(keys.saturating_sub(1))
        .map_err(|_| EulerBakeError::KeyBudgetExceeded)?;

    let mut total_keys = 1usize;
    let mut approximated = false;
    for seg in 0..keys.saturating_sub(1) {
        if check_cancelled() {
            return Err(EulerBakeError::Cancelled);
        }
        let dt = channel.timestamps[seg + 1] - channel.timestamps[seg];
        let (steps, curved) = if step_mode {
            (1, false)
        } else {
            let polys = segment_polynomials(channel.interpolation, samples, seg, dt);
            polynomial_subdivisions(polys, config.max_chord_error, config.max_keys_per_channel)?
        };
        total_keys = total_keys
            .checked_add(steps)
            .filter(|&count| count <= config.max_keys_per_channel)
            .ok_or(EulerBakeError::KeyBudgetExceeded)?;
        approximated |= curved;
        interval_steps.push(steps);
    }

    let mut times = Vec::new();
    times
        .try_reserve_exact(total_keys)
        .map_err(|_| EulerBakeError::KeyBudgetExceeded)?;
    let mut rotations = Vec::new();
    rotations
        .try_reserve_exact(total_keys)
        .map_err(|_| EulerBakeError::KeyBudgetExceeded)?;

    let key_sample = |k: usize| samples[k * stride + stride / 2];
    let mut previous = euler_to_unit_quat(*order, key_sample(0).map(f64::from));
    times.push(channel.timestamps[0]);
    rotations.push(previous);

    for (seg, steps) in interval_steps.into_iter().enumerate() {
        let t0 = channel.timestamps[seg];
        let t1 = channel.timestamps[seg + 1];
        let dt = t1 - t0;
        let polys = if step_mode || steps == 1 {
            None
        } else {
            Some(segment_polynomials(channel.interpolation, samples, seg, dt))
        };
        for step in 1..=steps {
            if check_cancelled() {
                return Err(EulerBakeError::Cancelled);
            }
            let (time, angles) = if step == steps {
                (t1, key_sample(seg + 1).map(f64::from))
            } else {
                let u = step as f64 / steps as f64;
                let time = dt.mul_add(u, t0);
                let polys = polys.expect("polynomials computed for subdivided segment");
                let angles = polys.map(|[c0, c1, c2, c3]| c0 + u * (c1 + u * (c2 + u * c3)));
                (time, angles)
            };
            if times.last().is_some_and(|&last| last >= time) {
                return Err(EulerBakeError::TimestampCollision);
            }
            let mut next = euler_to_unit_quat(*order, angles);
            if quat_dot(previous, next) < 0.0 {
                next = next.map(|v| -v);
            }
            times.push(time);
            rotations.push(next);
            previous = next;
        }
    }

    let interpolation = if step_mode {
        AnimationInterpolation::Step
    } else {
        AnimationInterpolation::Slerp
    };
    let mut output = AnimationChannel::new(
        AnimationTarget::NodeRotation(*node),
        interpolation,
        times,
        AnimationValues::Quat(rotations),
    );
    output.extrapolation = channel.extrapolation;
    Ok(Some(LoweredEulerChannel {
        channel: output,
        approximated,
    }))
}

/// Returns cubic polynomial coefficients `[c0, c1, c2, c3]` for `p(u) = c0 + c1*u + c2*u^2 + c3*u^3`
/// on `u in [0, 1]` for each of the 3 Euler axes (in radians).
fn segment_polynomials(
    interpolation: AnimationInterpolation,
    samples: &[[f32; 3]],
    seg: usize,
    dt: f64,
) -> [[f64; 4]; 3] {
    match interpolation {
        AnimationInterpolation::Linear => {
            let p0 = samples[seg].map(f64::from);
            let p1 = samples[seg + 1].map(f64::from);
            std::array::from_fn(|axis| [p0[axis], p1[axis] - p0[axis], 0.0, 0.0])
        }
        AnimationInterpolation::CubicSpline => {
            let base0 = seg * 3;
            let base1 = (seg + 1) * 3;
            let p0 = samples[base0 + 1].map(f64::from);
            let m0 = samples[base0 + 2].map(|v| f64::from(v) * dt);
            let m1 = samples[base1].map(|v| f64::from(v) * dt);
            let p1 = samples[base1 + 1].map(f64::from);
            std::array::from_fn(|axis| {
                let dp = p1[axis] - p0[axis];
                [
                    p0[axis],
                    m0[axis],
                    3.0 * dp - 2.0 * m0[axis] - m1[axis],
                    -2.0 * dp + m0[axis] + m1[axis],
                ]
            })
        }
        AnimationInterpolation::Bezier => {
            let base0 = seg * 3;
            let base1 = (seg + 1) * 3;
            let b0 = samples[base0 + 1].map(f64::from);
            let b1 = samples[base0 + 2].map(f64::from);
            let b2 = samples[base1].map(f64::from);
            let b3 = samples[base1 + 1].map(f64::from);
            std::array::from_fn(|axis| {
                [
                    b0[axis],
                    3.0 * (b1[axis] - b0[axis]),
                    3.0 * (b0[axis] - 2.0 * b1[axis] + b2[axis]),
                    -b0[axis] + 3.0 * b1[axis] - 3.0 * b2[axis] + b3[axis],
                ]
            })
        }
        _ => unreachable!("step segments are not subdivided"),
    }
}

fn polynomial_subdivisions(
    polynomials: [[f64; 4]; 3],
    max_chord_error: f64,
    max_keys: usize,
) -> Result<(usize, bool), EulerBakeError> {
    let mut speed = 0.0;
    let mut acceleration = 0.0;
    let mut varying_axes = 0usize;
    for [c0, c1, c2, c3] in polynomials {
        if ![c0, c1, c2, c3].into_iter().all(f64::is_finite) {
            return Err(EulerBakeError::NonFiniteSample);
        }
        // Bernstein control points bound |p'(u)| and |p''(u)| over u in [0, 1].
        let v = c1
            .abs()
            .max((c1 + c2).abs())
            .max((c1 + 2.0 * c2 + 3.0 * c3).abs());
        let a = (2.0 * c2).abs().max((2.0 * c2 + 6.0 * c3).abs());
        speed += v;
        acceleration += a;
        varying_axes += usize::from(c1 != 0.0 || c2 != 0.0 || c3 != 0.0);
    }

    let curved = varying_axes > 1 || acceleration > 0.0;
    let arc_splits = speed / FRAC_PI_2;
    let splits = if !curved {
        // A linear change on a single axis follows a great circle exactly below a half turn.
        arc_splits
    } else {
        // For q = q1 * q2 * q3, |q''| <= A/2 + V^2/4; the shortest great circle has |q''| <= V^2/4.
        // Chord deviation between two paths sharing endpoints is bounded by sup(|q1''| + |q2''|)/8.
        let bound = (0.5 * acceleration + 0.5 * speed * speed) / 8.0;
        arc_splits.max((bound / max_chord_error).sqrt() * 1.001)
    };
    if !splits.is_finite() || splits > max_keys as f64 {
        return Err(EulerBakeError::KeyBudgetExceeded);
    }
    // Dyadic fractions preserve exact binary floating-point timestamps when the interval allows.
    let steps = (splits.ceil() as usize).max(1).next_power_of_two();
    if steps > max_keys {
        return Err(EulerBakeError::KeyBudgetExceeded);
    }
    Ok((steps, curved))
}

fn euler_to_unit_quat(order: EulerOrder, angles_radians: [f64; 3]) -> [f32; 4] {
    let two_turns = 4.0 * std::f64::consts::PI;
    let reduced = angles_radians.map(|a| (a % two_turns) as f32);
    order.to_quat(reduced).normalize_or_identity().to_array()
}

fn quat_dot(a: [f32; 4], b: [f32; 4]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| f64::from(x) * f64::from(y))
        .sum()
}
