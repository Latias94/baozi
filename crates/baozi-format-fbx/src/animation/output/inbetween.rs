use baozi_core::{AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{deform::MorphInbetween, invalid, tree::push};

use super::super::{
    TimeRange,
    signal::{Shape, Signal, narrow, union},
};

// Each of a hat's three thresholds can meet a cubic at most three times.
const MAX_CROSSINGS: usize = 9;

/// Composes one hat with an already blended FBX percent signal.
pub(super) fn channel(
    signal: &Signal,
    basis: MorphInbetween,
    range: TimeRange,
    target: AnimationTarget,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Option<AnimationChannel>, ImportError> {
    context.check_cancelled()?;
    if matches!(signal, Signal::Constant(percent) if *percent == basis.authored_percent) {
        return Ok(None);
    }
    let mut shape = Shape::default();
    shape.include(signal, context)?;
    let interpolation = match shape.interpolation() {
        Ok(mode) => mode,
        Err(reason) => return loss(target, reason, context),
    };
    let cubic = interpolation == AnimationInterpolation::CubicSpline;
    let stride = if cubic { 3 } else { 1 };
    let ticks = union([signal], range, budget, context)?;
    let mut times = budget.array(ticks.len(), "FBX in-between timestamps")?;
    let mut values = budget.array(
        ticks
            .len()
            .checked_mul(stride)
            .ok_or_else(|| invalid("in-between sample count overflow"))?,
        "FBX in-between samples",
    )?;
    let authored = narrow(basis.weight(basis.authored_percent))?;
    let mut left_knot = signal.at(range.start, range);
    let weight = narrow(basis.weight(left_knot.value))?;
    let mut changed = weight != authored;
    times.push(0.0);
    append_sample(&mut values, weight, 0.0, cubic, context)?;

    for ticks in ticks.windows(2) {
        context.check_cancelled()?;
        let [start, end_tick] = [ticks[0], ticks[1]];
        let right_knot = signal.at(end_tick, range);
        let end_time = range.seconds(range.start, end_tick);
        if end_time <= *times.last().expect("first sample") {
            return loss(
                target,
                "relative timestamps collide at f64 precision",
                context,
            );
        }
        if interpolation == AnimationInterpolation::Step {
            let weight = narrow(basis.weight(right_knot.value))?;
            changed |= weight != authored;
            times.push(end_time);
            values.push(weight);
        } else {
            let polynomial = signal.polynomial(start, end_tick, range);
            if !polynomial.into_iter().all(f64::is_finite) {
                return Err(invalid("in-between percent polynomial is not finite"));
            }
            let percent = [left_knot.value, right_knot.value];
            let mut roots = [Cut::default(); MAX_CROSSINGS];
            let count = crossings(polynomial, percent, basis, &mut roots);
            let mut left = Cut {
                fraction: 0.0,
                percent: percent[0],
            };
            let end = Cut {
                fraction: 1.0,
                percent: percent[1],
            };
            let start_time = *times.last().expect("first sample");
            let duration = range.seconds(start, end_tick);
            for right in roots[..count].iter().copied().chain([end]) {
                context.check_cancelled()?;
                let last_time = *times.last().expect("first sample");
                let time = if right.fraction == 1.0 {
                    end_time
                } else {
                    let candidate = right.fraction.mul_add(duration, start_time);
                    if candidate <= start_time || candidate >= end_time {
                        // Interior crossing rounded onto a segment endpoint at f64 precision.
                        continue;
                    }
                    candidate
                };
                if time <= last_time {
                    return loss(
                        target,
                        "in-between threshold crossings collide at f64 timestamp precision",
                        context,
                    );
                }
                let mut incoming = 0.0;
                if cubic {
                    let middle = left.fraction.midpoint(right.fraction);
                    // Compare shifted coefficients so close thresholds remain distinguishable.
                    let ramp =
                        basis.ramp(|level| evaluate(relative_to(polynomial, level), middle) >= 0.0);
                    if let Some((_, width)) = ramp {
                        let slope = |fraction| derivative(polynomial, fraction) / duration;
                        let outgoing = if left.fraction == 0.0 {
                            left_knot.rows(interpolation).0[2]
                        } else {
                            slope(left.fraction)
                        };
                        let right_slope = if right.fraction == 1.0 {
                            right_knot.rows(interpolation).0[0]
                        } else {
                            slope(right.fraction)
                        };
                        let outgoing = narrow(outgoing / width)?;
                        incoming = narrow(right_slope / width)?;
                        *values.last_mut().expect("outgoing tangent row") = outgoing;
                        changed |= outgoing != 0.0 || incoming != 0.0;
                    }
                }
                let weight = narrow(basis.weight(right.percent))?;
                changed |= weight != authored;
                push(&mut times, time, context)?;
                append_sample(&mut values, weight, incoming, cubic, context)?;
                left = right;
            }
        }
        left_knot = right_knot;
    }

    Ok(changed.then(|| {
        AnimationChannel::new(
            target,
            interpolation,
            times,
            AnimationValues::Scalar(values),
        )
    }))
}

fn append_sample(
    values: &mut Vec<f32>,
    weight: f32,
    incoming: f32,
    cubic: bool,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if cubic {
        push(values, incoming, context)?;
    }
    push(values, weight, context)?;
    if cubic {
        push(values, 0.0, context)?;
    }
    Ok(())
}

fn loss(
    target: AnimationTarget,
    reason: &str,
    context: &mut ImportContext<'_>,
) -> Result<Option<AnimationChannel>, ImportError> {
    context.recover(
        "fbx.animation_channel",
        format!("FBX animation {target:?}: {reason}; omitted channel"),
        None,
    )?;
    Ok(None)
}

#[derive(Clone, Copy, Default)]
struct Cut {
    fraction: f64,
    percent: f64,
}

fn crossings(
    polynomial: [f64; 4],
    ends: [f64; 2],
    basis: MorphInbetween,
    cuts: &mut [Cut; MAX_CROSSINGS],
) -> usize {
    let [_, c1, c2, c3] = polynomial;
    let mut splits = [0.0, 1.0, 1.0, 1.0];
    let mut split_count = 1;
    for point in stationary_points(c1, c2, c3).into_iter().flatten() {
        if point > 0.0 && point < 1.0 {
            splits[split_count] = point;
            split_count += 1;
        }
    }
    splits[..split_count].sort_unstable_by(f64::total_cmp);
    let splits = &splits[..=split_count];
    let mut count = 0;
    for percent in [
        (!basis.extrapolate_rise).then_some(basis.previous),
        Some(basis.full),
        basis.next,
    ]
    .into_iter()
    .flatten()
    {
        let shifted = relative_to(polynomial, percent);
        let mut fa = shifted[0];
        // A cubic has at most three monotone intervals, with at most one cut per interval.
        for pair in splits.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let fb = if b == 1.0 {
                ends[1] - percent
            } else {
                evaluate(shifted, b)
            };
            let fraction = if a == b {
                None
            } else if fa == 0.0 && a > 0.0 {
                Some(a)
            } else if fa != 0.0 && fb != 0.0 && fa.is_sign_positive() != fb.is_sign_positive() {
                let candidate = root(shifted, [a, b], [fa, fb]);
                (candidate > 0.0 && candidate < 1.0).then_some(candidate)
            } else {
                None
            };
            if let Some(fraction) = fraction {
                cuts[count] = Cut { fraction, percent };
                count += 1;
            }
            fa = fb;
        }
    }
    cuts[..count].sort_unstable_by(|a, b| a.fraction.total_cmp(&b.fraction));
    count
}

fn relative_to([c0, c1, c2, c3]: [f64; 4], level: f64) -> [f64; 4] {
    let delta = c0 - level;
    if delta.is_finite() {
        [delta, c1, c2, c3]
    } else {
        // Halving preserves the roots and keeps the shifted constant finite.
        [c0 * 0.5 - level * 0.5, c1 * 0.5, c2 * 0.5, c3 * 0.5]
    }
}

fn evaluate([c0, c1, c2, c3]: [f64; 4], fraction: f64) -> f64 {
    c3.mul_add(fraction, c2)
        .mul_add(fraction, c1)
        .mul_add(fraction, c0)
}

fn derivative([_, c1, c2, c3]: [f64; 4], fraction: f64) -> f64 {
    (3.0 * fraction).mul_add(c3, 2.0 * c2).mul_add(fraction, c1)
}

fn stationary_points(c1: f64, c2: f64, c3: f64) -> [Option<f64>; 2] {
    let scale = c1.abs().max(c2.abs()).max(c3.abs());
    if scale == 0.0 {
        return [None; 2];
    }
    let [a, b, c] = [3.0 * (c3 / scale), 2.0 * (c2 / scale), c1 / scale];
    if a == 0.0 {
        return [(b != 0.0).then_some(-c / b), None];
    }
    let discriminant = b.mul_add(b, -4.0 * a * c);
    if discriminant < 0.0 {
        [None; 2]
    } else if discriminant == 0.0 {
        [Some(-b / (2.0 * a)), None]
    } else {
        let q = -0.5 * (b + discriminant.sqrt().copysign(b));
        [Some(q / a), Some(c / q)]
    }
}

fn root(polynomial: [f64; 4], [mut a, mut b]: [f64; 2], [mut fa, mut fb]: [f64; 2]) -> f64 {
    if polynomial[2] == 0.0 && polynomial[3] == 0.0 && polynomial[1] != 0.0 {
        return (-polynomial[0] / polynomial[1]).clamp(a, b);
    }
    // Positive float encodings are ordered. Bisecting them also resolves roots very close
    // to zero without rounding a crossing to an integer FBX tick.
    while b.to_bits() - a.to_bits() > 1 {
        let middle = f64::from_bits(a.to_bits() + (b.to_bits() - a.to_bits()) / 2);
        let value = evaluate(polynomial, middle);
        if value == 0.0 {
            return middle;
        }
        if value.is_sign_positive() == fa.is_sign_positive() {
            [a, fa] = [middle, value];
        } else {
            [b, fb] = [middle, value];
        }
    }
    if fa.abs() < fb.abs() { a } else { b }
}
