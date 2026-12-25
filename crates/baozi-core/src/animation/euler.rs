use std::f64::consts::FRAC_PI_2;

use crate::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, EulerOrder,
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
    /// Allow lowering channels whose [`AnimationExtrapolation::Linear`] behavior outside the
    /// authored key range cannot be faithfully preserved by spherical linear extrapolation
    /// (for example, clamp-only export formats that emit their own extrapolation loss warning).
    pub allow_extrapolation_approximation: bool,
}

impl Default for EulerBakeConfig {
    fn default() -> Self {
        Self {
            max_chord_error: DEFAULT_EULER_MAX_CHORD_ERROR,
            max_keys_per_channel: DEFAULT_EULER_MAX_KEYS,
            allow_extrapolation_approximation: false,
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
    /// Resampled timestamps collided or could not meet the chord error tolerance at `f64` precision.
    TimestampCollision,
    /// Channel extrapolation cannot be faithfully represented by a quaternion track.
    UnsupportedExtrapolation,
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
                f.write_str("resampled Euler times collide or lose precision at f64 resolution")
            }
            Self::UnsupportedExtrapolation => f.write_str(
                "Euler channel uses Linear extrapolation that cannot be preserved faithfully as Slerp",
            ),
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
    let mut interval_plan = Vec::new();
    interval_plan
        .try_reserve_exact(keys.saturating_sub(1))
        .map_err(|_| EulerBakeError::KeyBudgetExceeded)?;

    let mut total_keys = 1usize;
    let mut approximated = false;
    let seg_count = keys.saturating_sub(1);
    for seg in 0..seg_count {
        if check_cancelled() {
            return Err(EulerBakeError::Cancelled);
        }
        let dt = channel.timestamps[seg + 1] - channel.timestamps[seg];
        let (steps, curved, bound) = if step_mode {
            (1, false, 0.0)
        } else {
            let polys = segment_polynomials(channel.interpolation, samples, seg, dt);
            if !config.allow_extrapolation_approximation
                && channel.extrapolation == AnimationExtrapolation::Linear
                && (seg == 0 || seg + 1 == seg_count)
                && !is_linear_single_axis(channel.interpolation, polys)
            {
                return Err(EulerBakeError::UnsupportedExtrapolation);
            }
            polynomial_subdivisions(polys, config.max_chord_error, config.max_keys_per_channel)?
        };
        total_keys = total_keys
            .checked_add(steps)
            .filter(|&count| count <= config.max_keys_per_channel)
            .ok_or(EulerBakeError::KeyBudgetExceeded)?;
        approximated |= curved;
        interval_plan.push((steps, curved, bound));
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
    let mut previous = euler_f32_to_unit_quat(*order, key_sample(0));
    times.push(channel.timestamps[0]);
    rotations.push(previous);

    for (seg, (steps, curved, bound)) in interval_plan.into_iter().enumerate() {
        let t0 = channel.timestamps[seg];
        let t1 = channel.timestamps[seg + 1];
        let dt = t1 - t0;
        let polys = if step_mode || steps == 1 {
            None
        } else {
            Some(segment_polynomials(channel.interpolation, samples, seg, dt))
        };
        let mut prev_u = 0.0_f64;
        for step in 1..=steps {
            if check_cancelled() {
                return Err(EulerBakeError::Cancelled);
            }
            let (time, next_raw, actual_u) = if step == steps {
                (t1, euler_f32_to_unit_quat(*order, key_sample(seg + 1)), 1.0)
            } else {
                let target_u = step as f64 / steps as f64;
                let time = dt.mul_add(target_u, t0);
                let actual_u = ((time - t0) / dt).clamp(0.0, 1.0);
                let polys = polys.expect("polynomials computed for subdivided segment");
                let angles_f64 = polys
                    .map(|[c0, c1, c2, c3]| c0 + actual_u * (c1 + actual_u * (c2 + actual_u * c3)));
                let angles_f32 = angles_f64.map(|a| a as f32);
                if !angles_f32.into_iter().all(f32::is_finite) {
                    return Err(EulerBakeError::NonFiniteSample);
                }
                (time, euler_f32_to_unit_quat(*order, angles_f32), actual_u)
            };
            if times.last().is_some_and(|&last| last >= time) {
                return Err(EulerBakeError::TimestampCollision);
            }
            let du = actual_u - prev_u;
            if curved && bound * du * du > config.max_chord_error * 1.05 {
                return Err(EulerBakeError::TimestampCollision);
            }
            prev_u = actual_u;
            let mut next = next_raw;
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

fn is_linear_single_axis(
    interpolation: AnimationInterpolation,
    polynomials: [[f64; 4]; 3],
) -> bool {
    if interpolation != AnimationInterpolation::Linear {
        return false;
    }
    let varying = polynomials
        .iter()
        .filter(|[_, c1, c2, c3]| *c1 != 0.0 || *c2 != 0.0 || *c3 != 0.0)
        .count();
    varying <= 1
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
) -> Result<(usize, bool, f64), EulerBakeError> {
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
    let bound = if curved {
        // For q = q1 * q2 * q3, |q''| <= A/2 + V^2/4; the shortest great circle has |q''| <= V^2/4.
        // Chord deviation between two paths sharing endpoints is bounded by sup(|q1''| + |q2''|)/8.
        (0.5 * acceleration + 0.5 * speed * speed) / 8.0
    } else {
        0.0
    };
    let splits = if !curved {
        // A linear change on a single axis follows a great circle exactly below a half turn.
        arc_splits
    } else {
        arc_splits.max((bound / max_chord_error).sqrt() * 1.001)
    };
    let max_pow2 = 1usize << (usize::BITS - 1);
    let effective_cap = max_keys.min(max_pow2);
    if !splits.is_finite() || splits > effective_cap as f64 {
        return Err(EulerBakeError::KeyBudgetExceeded);
    }
    // Dyadic fractions preserve exact binary floating-point timestamps when the interval allows.
    let steps = (splits.ceil() as usize)
        .max(1)
        .checked_next_power_of_two()
        .ok_or(EulerBakeError::KeyBudgetExceeded)?;
    if steps > max_keys {
        return Err(EulerBakeError::KeyBudgetExceeded);
    }
    Ok((steps, curved, bound))
}

fn euler_f32_to_unit_quat(order: EulerOrder, angles_radians: [f32; 3]) -> [f32; 4] {
    order
        .to_quat(angles_radians)
        .normalize_or_identity()
        .to_array()
}

fn quat_dot(a: [f32; 4], b: [f32; 4]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| f64::from(x) * f64::from(y))
        .sum()
}
