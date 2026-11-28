use std::f64::consts::FRAC_PI_2;

use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, EulerOrder, NodeId,
    Quat,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::invalid;

use super::{
    TimeRange,
    signal::{Signal, narrow},
};

// An orientation error of 4 * asin(MAX_CHORD_ERROR / 2), below 0.003 degrees.
const MAX_CHORD_ERROR: f64 = 2e-5;
const MAX_SUBDIVISIONS: usize = 2048;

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
        speed += a
            .abs()
            .max((a + b).abs())
            .max((a + 2.0 * b + 3.0 * c).abs());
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
    let previous = Quat::from_array(values[values.len() - 1]);
    values.push(if previous.dot(quaternion) < 0.0 {
        row.map(|value| -value)
    } else {
        row
    });
}
