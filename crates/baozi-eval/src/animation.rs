pub(crate) mod pointers;

use std::array::from_fn;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationPointerValue, AnimationTarget, AnimationValues, AuthoredTransform, CancellationToken,
    GltfAnimationPointer, GltfPointerHost, NodeId, Quat, Scene, Vec3,
};

use crate::{EvalError, checkpoint};

/// Overlays a clip on the supplied authored transforms, weights and visibility.
pub(crate) fn sample(
    scene: &Scene,
    clip: &AnimationClip,
    time_seconds: f64,
    locals: &mut [AuthoredTransform],
    weights: &mut [Vec<f32>],
    visibility: &mut [bool],
    token: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    for (index, channel) in clip.channels.iter().enumerate() {
        checkpoint(token, index)?;
        if let AnimationTarget::Pointer(path) = &channel.target {
            let pointer = GltfAnimationPointer::parse(path).ok_or(EvalError::Unsupported(
                "opaque animation pointer targets have no generic pose binding",
            ))?;
            if let GltfPointerHost::Node(id) = pointer.host() {
                let visible = visibility
                    .get_mut(id.index())
                    .ok_or(EvalError::InvalidData(
                        "visibility node index is out of range",
                    ))?;
                let sampled = pointers::sample_channel(
                    channel,
                    time_seconds,
                    pointer,
                    AnimationPointerValue::Bool(scene[id].visible),
                )?;
                *visible = sampled
                    .as_bool()
                    .ok_or(EvalError::InvalidData("visibility sample is not boolean"))?;
            }
        } else {
            sample_channel(channel, time_seconds, locals, weights, token)?;
        }
    }
    Ok(())
}

fn sample_channel(
    channel: &AnimationChannel,
    time: f64,
    locals: &mut [AuthoredTransform],
    weights: &mut [Vec<f32>],
    token: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let stride = match channel.interpolation {
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3,
        AnimationInterpolation::Step | AnimationInterpolation::Linear => 1,
        AnimationInterpolation::Slerp => {
            if !matches!(channel.values, AnimationValues::Quat(_)) {
                return Err(EvalError::InvalidData("slerp requires quaternion samples"));
            }
            1
        }
        _ => return Err(EvalError::Unsupported("animation interpolation")),
    };
    let count = channel
        .timestamps
        .len()
        .checked_mul(stride)
        .ok_or(EvalError::InvalidData("animation sample count overflow"))?;
    let Some(sample) = Sample::at(channel, time, stride)? else {
        return Ok(());
    };

    match (&channel.target, &channel.values) {
        (AnimationTarget::NodeTranslation(node), AnimationValues::Vec3(values)) => {
            let (translation, _, _) = local_trs(locals, *node)?;
            *translation = sample.vector(values, count)?;
        }
        (AnimationTarget::NodeScale(node), AnimationValues::Vec3(values)) => {
            let (_, _, scale) = local_trs(locals, *node)?;
            *scale = sample.vector(values, count)?;
        }
        (AnimationTarget::NodeEulerRotation { node, order }, AnimationValues::Vec3(values)) => {
            let (_, rotation, _) = local_trs(locals, *node)?;
            *rotation = order.to_quat(sample.vector(values, count)?.to_array());
        }
        (AnimationTarget::NodeRotation(node), AnimationValues::Quat(values)) => {
            let (_, rotation, _) = local_trs(locals, *node)?;
            check_sample_count(values.len(), count)?;
            *rotation = sample.rotation(values, channel.interpolation)?;
        }
        (
            AnimationTarget::MeshInstanceMorphWeights(instance),
            AnimationValues::MorphWeights {
                target_count,
                values,
            },
        ) => {
            let output = weights
                .get_mut(instance.index())
                .filter(|output| !output.is_empty() && output.len() == *target_count)
                .ok_or(EvalError::InvalidData(
                    "invalid grouped morph weight target",
                ))?;
            if count.checked_mul(*target_count) != Some(values.len()) {
                return Err(EvalError::InvalidData("invalid animation sample count"));
            }
            for (lane, output) in output.iter_mut().enumerate() {
                checkpoint(token, lane)?;
                *output = narrow(sample.component(|index| values[index * target_count + lane]))?;
            }
        }
        (
            AnimationTarget::SparseMorphWeight {
                instance,
                target_index,
            },
            AnimationValues::Scalar(values),
        ) => {
            let output = weights
                .get_mut(instance.index())
                .and_then(|weights| weights.get_mut(*target_index as usize))
                .ok_or(EvalError::InvalidData("invalid sparse morph weight target"))?;
            check_sample_count(values.len(), count)?;
            *output = narrow(sample.component(|index| values[index]))?;
        }
        _ => {
            return Err(EvalError::InvalidData(
                "animation target and values disagree",
            ));
        }
    }
    Ok(())
}

fn local_trs(
    locals: &mut [AuthoredTransform],
    node: NodeId,
) -> Result<(&mut Vec3, &mut Quat, &mut Vec3), EvalError> {
    let transform = locals.get_mut(node.index()).ok_or(EvalError::InvalidData(
        "animation node index is out of range",
    ))?;
    let AuthoredTransform::Trs {
        translation,
        rotation,
        scale,
    } = transform
    else {
        return Err(EvalError::InvalidData(
            "animation requires an authored TRS transform",
        ));
    };
    Ok((translation, rotation, scale))
}

fn check_sample_count(actual: usize, expected: usize) -> Result<(), EvalError> {
    if actual != expected {
        return Err(EvalError::InvalidData("invalid animation sample count"));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Sample {
    Key(usize),
    Line {
        from: usize,
        to: usize,
        factor: f64,
    },
    Cubic {
        first_sample: usize,
        basis: [f64; 4],
        control_scale: f64,
    },
    Tangent {
        value: usize,
        derivative: usize,
        seconds: f64,
    },
}

impl Sample {
    fn at(
        channel: &AnimationChannel,
        mut time: f64,
        stride: usize,
    ) -> Result<Option<Self>, EvalError> {
        let keys = &channel.timestamps;
        let Some((&first, &last)) = keys.first().zip(keys.last()) else {
            return Err(EvalError::InvalidData("animation channel has no keys"));
        };
        if !first.is_finite() || !last.is_finite() {
            return Err(EvalError::NonFinite("animation key time"));
        }
        if first < 0.0 || (keys.len() > 1 && last <= first) {
            return Err(EvalError::InvalidData("invalid animation key range"));
        }
        let interpolation = channel.interpolation;
        let value_at = |key| key_value(key, stride);
        if time < first || time > last {
            let before = time < first;
            let edge = Self::Key(value_at(if before { 0 } else { keys.len() - 1 }));
            match channel.extrapolation {
                AnimationExtrapolation::SourceDefault => return Ok(None),
                AnimationExtrapolation::Clamp => return Ok(Some(edge)),
                AnimationExtrapolation::Linear => {
                    let sample = if keys.len() == 1 || interpolation == AnimationInterpolation::Step
                    {
                        edge
                    } else {
                        Self::extend(channel, time, stride, before)?
                    };
                    return Ok(Some(sample));
                }
                AnimationExtrapolation::Repeat | AnimationExtrapolation::PingPong => {
                    if keys.len() == 1 {
                        return Ok(Some(edge));
                    }
                    time = wrap_time(
                        time,
                        first,
                        last,
                        channel.extrapolation == AnimationExtrapolation::PingPong,
                    );
                }
                _ => return Err(EvalError::Unsupported("animation extrapolation")),
            }
        }

        let right = keys.partition_point(|&key| key <= time);
        let left = right
            .checked_sub(1)
            .ok_or(EvalError::InvalidData("invalid animation key interval"))?;
        let first_sample = value_at(left);
        let start_time = keys[left];
        if !start_time.is_finite() {
            return Err(EvalError::NonFinite("animation key time"));
        }
        if !(0.0..=time).contains(&start_time) {
            return Err(EvalError::InvalidData("invalid animation key interval"));
        }
        if start_time == time || interpolation == AnimationInterpolation::Step {
            return Ok(Some(Self::Key(first_sample)));
        }
        let &end_time = keys
            .get(right)
            .ok_or(EvalError::InvalidData("missing animation key"))?;
        if !end_time.is_finite() {
            return Err(EvalError::NonFinite("animation key time"));
        }
        if end_time <= time {
            return Err(EvalError::InvalidData("invalid animation key interval"));
        }
        let duration = end_time - start_time;
        let t = (time - start_time) / duration;
        let u = 1.0 - t;
        let sample = match interpolation {
            AnimationInterpolation::CubicSpline => Self::Cubic {
                first_sample,
                basis: [
                    (1.0 + 2.0 * t) * u * u,
                    t * u * u,
                    -t * t * u,
                    (1.0 + 2.0 * u) * t * t,
                ],
                control_scale: duration,
            },
            AnimationInterpolation::Bezier => Self::Cubic {
                first_sample,
                basis: [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t],
                control_scale: 1.0,
            },
            _ => Self::Line {
                from: first_sample,
                to: value_at(right),
                factor: t,
            },
        };
        Ok(Some(sample))
    }

    fn extend(
        channel: &AnimationChannel,
        time: f64,
        stride: usize,
        before: bool,
    ) -> Result<Self, EvalError> {
        let keys = &channel.timestamps;
        let last = keys.len() - 1;
        let (edge, neighbor) = if before { (0, 1) } else { (last, last - 1) };
        let endpoint = keys[edge];
        let neighbor_time = keys[neighbor];
        if !neighbor_time.is_finite() {
            return Err(EvalError::NonFinite("animation key time"));
        }
        if neighbor_time < 0.0
            || (before && neighbor_time <= endpoint)
            || (!before && neighbor_time >= endpoint)
        {
            return Err(EvalError::InvalidData("invalid animation key interval"));
        }
        let value = key_value(edge, stride);
        let elapsed = time - endpoint;
        let interval = neighbor_time - endpoint;
        let factor = || {
            if elapsed.is_finite() {
                elapsed / interval
            } else {
                time / interval - endpoint / interval
            }
        };
        // Continue the derivative of the first or last segment.
        let adjacent_control = || if before { value + 1 } else { value - 1 };
        Ok(match channel.interpolation {
            AnimationInterpolation::CubicSpline => Self::Tangent {
                value,
                derivative: adjacent_control(),
                seconds: elapsed,
            },
            AnimationInterpolation::Bezier => Self::Line {
                from: value,
                to: adjacent_control(),
                factor: 3.0 * factor(),
            },
            _ => Self::Line {
                from: value,
                to: key_value(neighbor, stride),
                factor: factor(),
            },
        })
    }

    fn component(self, read: impl Fn(usize) -> f32) -> f64 {
        let read = |index| f64::from(read(index));
        match self {
            Self::Key(index) => read(index),
            Self::Line { from, to, factor } => {
                let base = read(from);
                add_scaled(base, read(to) - base, factor)
            }
            Self::Cubic {
                first_sample,
                basis: [a, b, c, d],
                control_scale,
            } => {
                let [start, outgoing, incoming, end] = from_fn(|i| read(first_sample + i));
                (a * start + d * end) + (b * outgoing + c * incoming) * control_scale
            }
            Self::Tangent {
                value,
                derivative,
                seconds,
            } => add_scaled(read(value), read(derivative), seconds),
        }
    }

    fn components<const N: usize>(self, values: &[[f32; N]]) -> [f64; N] {
        from_fn(|lane| self.component(|index| values[index][lane]))
    }

    fn vector(self, values: &[[f32; 3]], count: usize) -> Result<Vec3, EvalError> {
        check_sample_count(values.len(), count)?;
        let [x, y, z] = self.components(values);
        Ok(Vec3::new(narrow(x)?, narrow(y)?, narrow(z)?))
    }

    fn rotation(
        self,
        values: &[[f32; 4]],
        interpolation: AnimationInterpolation,
    ) -> Result<Quat, EvalError> {
        // glTF LINEAR rotation channels also follow the shortest spherical arc.
        let parts = match (self, interpolation) {
            (
                Self::Line { from, to, factor },
                AnimationInterpolation::Linear | AnimationInterpolation::Slerp,
            ) => shortest_slerp(values[from], values[to], factor)?,
            _ => unit_quaternion(self.components(values))?,
        };
        Ok(Quat::from_array(parts.map(|part| part as f32)))
    }
}

fn key_value(key: usize, stride: usize) -> usize {
    // Cubic keys store [incoming, value, outgoing].
    key * stride + stride / 2
}

fn add_scaled(base: f64, slope: f64, amount: f64) -> f64 {
    if slope == 0.0 {
        base
    } else {
        base + slope * amount
    }
}

fn narrow(value: f64) -> Result<f32, EvalError> {
    let value = value as f32;
    value
        .is_finite()
        .then_some(value)
        .ok_or(EvalError::NonFinite("animation sample"))
}

fn wrap_time(time: f64, first: f64, last: f64, mirrored: bool) -> f64 {
    let span = last - first;
    // Use half-seconds when the mirrored period would exceed the f64 range.
    let scale = if mirrored && span > f64::MAX / 2.0 {
        0.5
    } else {
        1.0
    };
    let period = span * scale * if mirrored { 2.0 } else { 1.0 };
    // Reduce both operands before subtracting to retain the origin for distant samples.
    let time = (time * scale) % period;
    let origin = (first * scale) % period;
    let offset = time - origin;
    let phase = if offset.is_finite() {
        offset
    } else {
        (time + period) - origin
    }
    .rem_euclid(period);
    let offset = if mirrored {
        phase.min(period - phase)
    } else {
        phase
    };
    (first + offset / scale).min(last)
}

fn unit_quaternion(parts: [f64; 4]) -> Result<[f64; 4], EvalError> {
    if !parts.into_iter().all(f64::is_finite) {
        return Err(EvalError::NonFinite("animation rotation"));
    }
    let largest = parts.into_iter().map(f64::abs).fold(0.0, f64::max);
    if largest == 0.0 {
        return Err(EvalError::InvalidData(
            "animation produced a zero quaternion",
        ));
    }
    let scaled = parts.map(|part| part / largest);
    let length = dot(scaled, scaled).sqrt();
    Ok(scaled.map(|part| part / length))
}

fn dot(a: [f64; 4], b: [f64; 4]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn shortest_slerp(from: [f32; 4], to: [f32; 4], factor: f64) -> Result<[f64; 4], EvalError> {
    let from = unit_quaternion(from.map(f64::from))?;
    let mut to = unit_quaternion(to.map(f64::from))?;
    if dot(from, to) < 0.0 {
        to = to.map(|part| -part);
    }
    let delta = from_fn(|lane| to[lane] - from[lane]);
    let chord_squared = dot(delta, delta);
    if chord_squared == 0.0 {
        return Ok(from);
    }
    // The chord gives a stable angle even when the dot product rounds to one.
    let angle = 2.0 * (0.5 * chord_squared.sqrt()).asin();
    let (sin, cos) = (factor * angle).sin_cos();
    let sine_ratio = sin / angle.sin();
    unit_quaternion(from_fn(|lane| {
        from[lane] * cos + (delta[lane] + from[lane] * (0.5 * chord_squared)) * sine_ratio
    }))
}
