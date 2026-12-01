use std::f64::consts::FRAC_PI_2;

use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, EulerOrder, NodeId,
    Quat,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::invalid;

use super::{
    TimeRange,
    layers::{Accumulation, Blend, fraction, push_sample, refine},
    signal::{Shape, Signal, narrow, union},
};

// An orientation error of 4 * asin(MAX_CHORD_ERROR / 2), below 0.003 degrees.
const MAX_CHORD_ERROR: f64 = 2e-5;
const MAX_SUBDIVISIONS: usize = 2048;

pub(super) struct RotationLayer<'a> {
    pub(super) blend: Option<Blend<'a>>,
    pub(super) signals: [Signal; 3],
}

pub(super) struct ComposedRotation<'a> {
    pub(super) node: NodeId,
    pub(super) order: EulerOrder,
    pub(super) defaults: [f64; 3],
    pub(super) layers: &'a [RotationLayer<'a>],
    pub(super) range: TimeRange,
}

impl ComposedRotation<'_> {
    pub(super) fn channel(
        &self,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<AnimationChannel>, ImportError> {
        let signals = self.layers.iter().flat_map(|layer| {
            layer
                .signals
                .iter()
                .chain(layer.blend.map(|blend| blend.weight))
        });
        let mut shape = Shape::default();
        for signal in signals.clone() {
            shape.include(signal, context)?;
        }
        let step = match shape.interpolation() {
            Ok(AnimationInterpolation::Step) => true,
            Ok(_) => false,
            Err(reason) => {
                context.recover(
                    "fbx.animation_channel",
                    format!(
                        "FBX animation rotation on node {}: {reason}; omitted channel",
                        self.node.index()
                    ),
                    None,
                )?;
                return Ok(None);
            }
        };
        let ticks = union(signals, self.range, budget, context)?;
        let mut samples = budget.array(ticks.len(), "FBX composed rotation samples")?;
        let rest = quaternion(self.order, self.defaults)?;
        let at = |tick| self.at(tick, context);
        samples.push((self.range.start, at(self.range.start)?));
        for pair in ticks.windows(2) {
            let a = *samples.last().expect("initial rotation sample");
            let b = (pair[1], at(pair[1])?);
            if step {
                samples.push(b);
                continue;
            }
            let max_span = self.max_span(a.0, b.0, budget, context)?;
            let fits = |sample, [left, right]: [Quat; 2], u| {
                chord_error(sample, left.slerp(right, u as f32)) <= MAX_CHORD_ERROR * 0.5
            };
            refine([a, b], max_span, context, &at, &fits, &mut |sample| {
                push_sample(&mut samples, sample, budget)
            })?;
        }
        if samples.iter().all(|&(_, q)| chord_error(q, rest) < 1e-7) {
            return Ok(None);
        }

        let mut times = budget.array(samples.len(), "FBX composed rotation timestamps")?;
        let mut values = budget.array(samples.len(), "FBX composed rotation values")?;
        for (tick, value) in samples {
            context.check_cancelled()?;
            let time = self.range.seconds(self.range.start, tick);
            if times.last().is_some_and(|last| *last >= time) {
                context.recover(
                    "fbx.animation_channel",
                    "FBX composed rotation timestamps collide at f64 precision; omitted channel",
                    None,
                )?;
                return Ok(None);
            }
            times.push(time);
            append_quaternion(&mut values, value);
        }
        let interpolation = if step {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Slerp
        };
        Ok(Some(AnimationChannel::new(
            AnimationTarget::NodeRotation(self.node),
            interpolation,
            times,
            AnimationValues::Quat(values),
        )))
    }

    fn at(&self, tick: i64, context: &ImportContext<'_>) -> Result<Quat, ImportError> {
        let mut result = Orientation::Euler(self.defaults);
        for layer in self.layers {
            context.check_cancelled()?;
            let angles = layer
                .signals
                .each_ref()
                .map(|signal| signal.at(tick, self.range).value);
            let Some(blend) = layer.blend else {
                result = Orientation::Euler(angles);
                continue;
            };
            let weight = fraction(blend.weight.at(tick, self.range).value);
            if weight == 0.0 {
                continue;
            }
            if blend.accumulation == Accumulation::Rotation {
                let base = result.quaternion(self.order)?;
                let next = quaternion(self.order, angles)?;
                let blended = if blend.additive {
                    base * Quat::IDENTITY.slerp(next, weight as f32)
                } else {
                    base.slerp(next, weight as f32)
                };
                result = Orientation::Quaternion(blended);
            } else {
                let base = result.euler(self.order)?;
                let base_weight = blend.base_weight(weight);
                result = Orientation::Euler(std::array::from_fn(|i| {
                    base[i] * base_weight + angles[i] * weight
                }));
            }
        }
        result.quaternion(self.order)
    }

    fn max_span(
        &self,
        start: i64,
        end: i64,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<i128, ImportError> {
        // Bound input angle travel to prevent handle/winding aliasing at the probes.
        let mut travel = 0.0;
        for layer in self.layers {
            context.check_cancelled()?;
            for signal in &layer.signals {
                let [_, a, b, c] = signal.polynomial(start, end, self.range);
                travel += derivative_bound(a, b, c).to_radians();
            }
            if let Some(blend) = layer.blend {
                let [_, a, b, c] = blend.weight.polynomial(start, end, self.range);
                travel += derivative_bound(a, b, c) * (std::f64::consts::PI / 100.0);
            }
        }
        if !travel.is_finite() {
            return Err(invalid("non-finite FBX rotation layer travel"));
        }
        let splits = (travel / FRAC_PI_2).ceil().max(1.0);
        let span = i128::from(end) - i128::from(start);
        let max_span = ((span as f64 / splits) as i128).max(1);
        let count = usize::try_from((span - 1) / max_span + 1)
            .map_err(|_| invalid("FBX rotation layer sample count overflow"))?;
        budget.check_array::<(i64, Quat)>(count)?;
        Ok(max_span)
    }
}

fn derivative_bound(a: f64, b: f64, c: f64) -> f64 {
    a.abs()
        .max((a + b).abs())
        .max((a + 2.0 * b + 3.0 * c).abs())
}

fn chord_error(left: Quat, right: Quat) -> f64 {
    let sign = f64::from(left.dot(right)).signum();
    left.to_array()
        .into_iter()
        .zip(right.to_array())
        .map(|(a, b)| (f64::from(a) - sign * f64::from(b)).powi(2))
        .sum::<f64>()
        .sqrt()
}

enum Orientation {
    Euler([f64; 3]),
    Quaternion(Quat),
}

impl Orientation {
    fn quaternion(self, order: EulerOrder) -> Result<Quat, ImportError> {
        match self {
            Self::Euler(angles) => quaternion(order, angles),
            Self::Quaternion(value) => Ok(value.normalize_or_identity()),
        }
    }

    fn euler(self, order: EulerOrder) -> Result<[f64; 3], ImportError> {
        let q = match self {
            Self::Euler(angles) => return Ok(angles),
            Self::Quaternion(q) => q,
        };
        let ([i, j, k], sign) = match order {
            EulerOrder::Xyz => ([0, 1, 2], 1.0),
            EulerOrder::Xzy => ([0, 2, 1], -1.0),
            EulerOrder::Yxz => ([1, 0, 2], -1.0),
            EulerOrder::Yzx => ([1, 2, 0], 1.0),
            EulerOrder::Zxy => ([2, 0, 1], 1.0),
            EulerOrder::Zyx => ([2, 1, 0], -1.0),
            _ => return Err(invalid("unsupported FBX Euler order")),
        };
        let parts = q.to_array().map(f64::from);
        let [x, y, z] = [i, j, k].map(|axis| sign * parts[axis]);
        let w = parts[3];
        let scale = 2.0 / (x * x + y * y + z * z + w * w);
        let middle = (scale * (w * y + x * z)).clamp(-1.0, 1.0);
        let (first, last) = if middle.abs() < 1.0 - 1e-12 {
            (
                (scale * (w * x - y * z)).atan2(1.0 - scale * (x * x + y * y)),
                (scale * (w * z - x * y)).atan2(1.0 - scale * (y * y + z * z)),
            )
        } else {
            (
                (scale * (w * x + y * z)).atan2(1.0 - scale * (x * x + z * z)),
                0.0,
            )
        };
        let mut angles = [0.0; 3];
        angles[i] = sign * first.to_degrees();
        angles[j] = sign * middle.asin().to_degrees();
        angles[k] = sign * last.to_degrees();
        Ok(angles)
    }
}

pub(super) struct Rotation<'a> {
    pub(super) node: NodeId,
    pub(super) order: EulerOrder,
    pub(super) signals: &'a [Signal; 3],
    pub(super) ticks: &'a [i64],
    pub(super) times: &'a [f64],
    pub(super) range: TimeRange,
}

impl Rotation<'_> {
    pub(super) fn channel(
        &self,
        interpolation: AnimationInterpolation,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Option<AnimationChannel>, ImportError> {
        let step = interpolation == AnimationInterpolation::Step;
        let mut subdivisions = budget.array(
            self.ticks.len().saturating_sub(1),
            "FBX rotation subdivisions",
        )?;
        let mut count = 1usize;
        for pair in self.ticks.windows(2) {
            context.check_cancelled()?;
            let divisions = if step {
                1
            } else {
                subdivision_count(self.polynomials(pair[0], pair[1]))
            };
            if divisions > MAX_SUBDIVISIONS {
                // The exact Euler track remains available when this rotation would need too many keys.
                return Ok(None);
            }
            subdivisions.push(divisions);
            count = count
                .checked_add(divisions)
                .ok_or_else(|| invalid("rotation sample count overflow"))?;
        }
        let mut times = budget.array(count, "FBX rotation sample timestamps")?;
        let mut values = budget.array(count, "FBX rotation samples")?;
        let angles_at = |tick| {
            self.signals
                .each_ref()
                .map(|signal| signal.at(tick, self.range).value)
        };
        times.push(self.times[0]);
        values.push(quaternion(self.order, angles_at(self.ticks[0]))?.to_array());
        for (index, divisions) in subdivisions.into_iter().enumerate() {
            let start = self.times[index];
            let end = self.times[index + 1];
            if !step && divisions > 1 {
                let polynomials = self.polynomials(self.ticks[index], self.ticks[index + 1]);
                let duration = end - start;
                let max_step = duration / divisions as f64 * 1.001;
                let mut previous = start;
                for i in 1..divisions {
                    context.check_cancelled()?;
                    let time = start + duration * (i as f64 / divisions as f64);
                    if time <= previous || time >= end || time - previous > max_step {
                        return Ok(None);
                    }
                    let u = (time - start) / duration;
                    let angles = polynomials.map(|[a, b, c, d]| a + u * (b + u * (c + u * d)));
                    times.push(time);
                    append_quaternion(&mut values, quaternion(self.order, angles)?);
                    previous = time;
                }
                if end - previous > max_step {
                    return Ok(None);
                }
            }
            times.push(end);
            append_quaternion(
                &mut values,
                quaternion(self.order, angles_at(self.ticks[index + 1]))?,
            );
        }
        let interpolation = if step {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Slerp
        };
        Ok(Some(AnimationChannel::new(
            AnimationTarget::NodeRotation(self.node),
            interpolation,
            times,
            AnimationValues::Quat(values),
        )))
    }

    fn polynomials(&self, start: i64, end: i64) -> [[f64; 4]; 3] {
        self.signals
            .each_ref()
            .map(|signal| signal.polynomial(start, end, self.range))
    }
}

fn subdivision_count(polynomials: [[f64; 4]; 3]) -> usize {
    let mut speed = 0.0;
    let mut acceleration = 0.0;
    let mut varying_axes = 0;
    for [constant, linear, quadratic, cubic] in polynomials {
        if ![constant, linear, quadratic, cubic]
            .into_iter()
            .all(f64::is_finite)
        {
            return usize::MAX;
        }
        let [a, b, c] = [linear, quadratic, cubic].map(f64::to_radians);
        // Bernstein control points bound the derivatives on the whole interval.
        speed += derivative_bound(a, b, c);
        acceleration += (2.0 * b).abs().max((2.0 * b + 6.0 * c).abs());
        varying_axes += usize::from(a != 0.0 || b != 0.0 || c != 0.0);
    }

    let arc_splits = speed / FRAC_PI_2;
    let splits = if varying_axes <= 1 && acceleration == 0.0 {
        // A linear change on one axis traces a great circle, even with other axes held nonzero.
        arc_splits
    } else {
        // For q = qx*qy*qz in any order, |q''| <= A/2 + V^2/4. The shortest
        // great circle has |q''| <= V^2/4. Each path differs from the shared
        // endpoint chord by at most sup |q''| / 8, scaled with the step squared.
        let bound = (0.5 * acceleration + 0.5 * speed * speed) / 8.0;
        arc_splits.max((bound / MAX_CHORD_ERROR).sqrt() * 1.001)
    };
    if !splits.is_finite() || splits > MAX_SUBDIVISIONS as f64 {
        return usize::MAX;
    }
    // Dyadic fractions also retain exact float times for common glTF-friendly key intervals.
    (splits.ceil() as usize).max(1).next_power_of_two()
}

fn quaternion(order: EulerOrder, degrees: [f64; 3]) -> Result<Quat, ImportError> {
    let mut radians = [0.0; 3];
    for (output, value) in radians.iter_mut().zip(degrees) {
        *output = narrow((value % 720.0).to_radians())?;
    }
    Ok(order.to_quat(radians))
}

fn append_quaternion(values: &mut Vec<[f32; 4]>, quaternion: Quat) {
    let row = quaternion.to_array();
    values.push(
        if values
            .last()
            .is_some_and(|&previous| Quat::from_array(previous).dot(quaternion) < 0.0)
        {
            row.map(|value| -value)
        } else {
            row
        },
    );
}
