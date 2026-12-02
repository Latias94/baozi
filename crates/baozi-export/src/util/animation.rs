use std::f64::consts::FRAC_PI_2;

use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, Quat,
};

use crate::{ExportContext, ExportError};

const MAX_KEYS: usize = 1 << 20;
const MULTI_AXIS_SPAN: f64 = 0.05;

/// Converts a step or linear intrinsic Euler channel to a quaternion channel.
///
/// For linear interpolation, extra keys keep fast single-axis spins and approximate
/// simultaneous rotation about multiple axes to within 0.001 radians. The latter
/// emits a representation loss using `approximation_code`. Tracks that use a different
/// interpolation or target return `None`. Input timestamps must be finite and strictly increasing.
///
/// # Errors
///
/// Returns an error on cancellation, invalid channels, output limits or rejected loss.
pub fn lower_euler_rotation(
    channel: &AnimationChannel,
    ctx: &mut ExportContext<'_>,
    approximation_code: &'static str,
) -> Result<Option<AnimationChannel>, ExportError> {
    let (AnimationTarget::NodeEulerRotation { node, order }, AnimationValues::Vec3(angles)) =
        (&channel.target, &channel.values)
    else {
        return Ok(None);
    };
    let linear = match channel.interpolation {
        AnimationInterpolation::Linear => true,
        AnimationInterpolation::Step => false,
        _ => return Ok(None),
    };
    if channel.timestamps.len() != angles.len() || angles.is_empty() {
        return Err(ExportError::invalid_data("invalid Euler key count"));
    }
    let mut previous_time = f64::NEG_INFINITY;
    for &time in &channel.timestamps {
        ctx.check_cancelled()?;
        if !time.is_finite() || time <= previous_time {
            return Err(ExportError::invalid_data(
                "Euler input times must be finite and strictly increasing",
            ));
        }
        previous_time = time;
    }
    let mut count = 1;
    let mut approximated = false;
    for pair in angles.windows(2) {
        ctx.check_cancelled()?;
        let (steps, curved) = subdivisions(pair[0], pair[1], linear)?;
        count += steps;
        if count > MAX_KEYS {
            return Err(too_many_keys());
        }
        approximated |= curved;
    }
    if approximated {
        ctx.warn_loss(
            approximation_code,
            "resampled simultaneous Euler rotation to spherical quaternion keys",
        )?;
    }
    let mut times = reserve(count)?;
    let mut rotations = reserve(count)?;
    let mut previous = order.to_quat(angles[0]).normalize_or_identity();
    times.push(channel.timestamps[0]);
    rotations.push(previous.to_array());
    for (pair, interval) in angles.windows(2).zip(channel.timestamps.windows(2)) {
        let (steps, _) = subdivisions(pair[0], pair[1], linear)?;
        for step in 1..=steps {
            ctx.check_cancelled()?;
            let (time, angles) = if step == steps {
                (interval[1], pair[1])
            } else {
                let fraction = step as f64 / steps as f64;
                (
                    (interval[1] - interval[0]).mul_add(fraction, interval[0]),
                    std::array::from_fn(|axis| {
                        let a = f64::from(pair[0][axis]);
                        let b = f64::from(pair[1][axis]);
                        (b - a).mul_add(fraction, a) as f32
                    }),
                )
            };
            if times.last().is_some_and(|&last| last >= time) {
                return Err(ExportError::invalid_data(
                    "resampled Euler times collide at f64 precision",
                ));
            }
            let mut next = order.to_quat(angles).normalize_or_identity();
            if previous.dot(next) < 0.0 {
                next = Quat::from_array(next.to_array().map(|value| -value));
            }
            times.push(time);
            rotations.push(next.to_array());
            previous = next;
        }
    }
    let interpolation = if linear {
        AnimationInterpolation::Slerp
    } else {
        AnimationInterpolation::Step
    };
    let mut output = AnimationChannel::new(
        AnimationTarget::NodeRotation(*node),
        interpolation,
        times,
        AnimationValues::Quat(rotations),
    );
    output.extrapolation = channel.extrapolation;
    Ok(Some(output))
}

fn subdivisions(
    first: [f32; 3],
    second: [f32; 3],
    linear: bool,
) -> Result<(usize, bool), ExportError> {
    if !linear {
        return Ok((1, false));
    }
    let deltas =
        std::array::from_fn::<_, 3, _>(|i| (f64::from(second[i]) - f64::from(first[i])).abs());
    let curved = deltas.iter().filter(|&&delta| delta != 0.0).count() > 1;
    // For total angular travel a, the Euler and spherical unit quaternion curves each have
    // second derivative bounded by (a/2)^2. Relative to their common chord, their difference
    // is at most a^2/16. A single active axis follows the geodesic exactly below a half turn.
    let cap = if curved { MULTI_AXIS_SPAN } else { FRAC_PI_2 };
    let steps = (deltas.into_iter().sum::<f64>() / cap).ceil().max(1.0);
    if steps > MAX_KEYS as f64 {
        return Err(too_many_keys());
    }
    // Dyadic cuts retain exact timestamps when the supplied duration permits it.
    Ok(((steps as usize).next_power_of_two(), curved))
}

fn reserve<T>(count: usize) -> Result<Vec<T>, ExportError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| too_many_keys())?;
    Ok(values)
}

fn too_many_keys() -> ExportError {
    ExportError::invalid_data("resampled Euler rotation exceeds the output key capacity")
}

#[cfg(test)]
mod tests {
    use baozi_core::{EulerOrder, NodeId};

    use super::*;
    use crate::{ExportErrorKind, ExportOptions};

    #[test]
    fn euler_timestamps_must_be_finite_and_strictly_increasing() {
        let options = ExportOptions::new();
        let mut ctx = ExportContext::new("animation.gltf", &options, false);
        let invalid_times: &[&[f64]] = &[
            &[f64::NAN],
            &[f64::INFINITY],
            &[f64::NEG_INFINITY],
            &[0.0, f64::NAN],
            &[0.0, f64::INFINITY],
            &[0.0, 0.0],
            &[1.0, 0.0],
        ];
        for interpolation in [AnimationInterpolation::Step, AnimationInterpolation::Linear] {
            for &times in invalid_times {
                let channel = AnimationChannel::new(
                    AnimationTarget::NodeEulerRotation {
                        node: NodeId(0),
                        order: EulerOrder::Xyz,
                    },
                    interpolation,
                    times.to_vec(),
                    AnimationValues::Vec3(vec![[0.0; 3]; times.len()]),
                );
                let error = lower_euler_rotation(&channel, &mut ctx, "test.euler").unwrap_err();
                assert!(
                    matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains("finite and strictly increasing")),
                    "{interpolation:?} {times:?}: {error}"
                );
            }
        }
    }
}
