use baozi_core::AnimationInterpolation;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::invalid;

use super::{Accumulation, Blend, evaluate, fraction, push_sample, refine};
use crate::animation::{
    TimeRange,
    curve::{Curve, Extrapolation, Key, Segment, UNWEIGHTED},
    signal::{Shape, Signal, union},
};

pub(super) fn blend(
    blend: Blend<'_>,
    base: Signal,
    layer: Signal,
    range: TimeRange,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Result<Signal, &'static str>, ImportError> {
    if let Signal::Constant(percent) = blend.weight {
        let weight = fraction(*percent);
        if blend.accumulation == Accumulation::Affine {
            return base
                .blend(
                    layer,
                    [blend.base_weight(weight), weight],
                    range,
                    budget,
                    context,
                )
                .map(Ok);
        }
        if blend.additive
            && let Signal::Constant(value) = layer
        {
            return base
                .blend(
                    Signal::Constant(0.0),
                    [power(value, weight), 0.0],
                    range,
                    budget,
                    context,
                )
                .map(Ok);
        }
        if blend.additive
            && weight == 1.0
            && let Signal::Constant(value) = base
        {
            return layer
                .blend(Signal::Constant(0.0), [value, 0.0], range, budget, context)
                .map(Ok);
        }
    }
    let inputs = [&base, &layer, blend.weight];
    let value = |[base, layer, percent]: [f64; 3]| {
        let weight = fraction(percent);
        let base_weight = blend.base_weight(weight);
        let value = if blend.accumulation == Accumulation::Scale {
            power(base, base_weight) * power(layer, weight)
        } else {
            base * base_weight + layer * weight
        };
        value
            .is_finite()
            .then_some(value)
            .ok_or_else(|| invalid("non-finite FBX layer sample"))
    };
    let at = |tick| value(inputs.map(|signal| signal.at(tick, range).value));
    if range.start == range.end
        || inputs
            .iter()
            .all(|signal| matches!(signal, Signal::Constant(_)))
    {
        return Ok(Ok(Signal::Constant(at(range.start)?)));
    }
    let mut shape = Shape::default();
    for signal in inputs {
        shape.include(signal, context)?;
    }
    let step = match shape.interpolation() {
        Ok(AnimationInterpolation::Step) => true,
        Ok(_) => false,
        Err(reason) => return Ok(Err(reason)),
    };
    let ticks = union(inputs, range, budget, context)?;
    let mut keys = budget.array(ticks.len(), "FBX layer samples")?;
    let segment = if step { Segment::Hold } else { Segment::Linear };
    let first = at(range.start)?;
    let mut flat = true;
    let mut emit = |(tick, value)| {
        flat &= value == first;
        push_sample(
            &mut keys,
            Key {
                tick,
                value,
                incoming: 0.0,
                outgoing: 0.0,
                segment,
                incoming_weight: UNWEIGHTED,
                outgoing_weight: UNWEIGHTED,
            },
            budget,
        )
    };
    let mut a = (range.start, first);
    emit(a)?;
    for pair in ticks.windows(2) {
        context.check_cancelled()?;
        let b = (pair[1], at(pair[1])?);
        if step {
            emit(b)?;
        } else {
            let polynomials = inputs.map(|signal| signal.polynomial(a.0, b.0, range));
            let width = range.seconds(a.0, b.0);
            let at = |tick| {
                let u = range.seconds(a.0, tick) / width;
                value(polynomials.map(|p| evaluate(p, u)))
            };
            let fits = |actual: f64, [a, b]: [f64; 2], u: f64| {
                let predicted = a * (1.0 - u) + b * u;
                (actual - predicted).abs() <= 1e-5 * actual.abs().max(1.0)
            };
            refine([a, b], i128::MAX, context, &at, &fits, &mut emit)?;
        }
        a = b;
    }
    if flat {
        return Ok(Ok(Signal::Constant(first)));
    }
    let curve = Curve {
        keys,
        pre: Extrapolation::Clamp,
        post: Extrapolation::Clamp,
    };
    Signal::read(Some(&curve), first, range, budget, context).map(Ok)
}

fn power(value: f64, weight: f64) -> f64 {
    // FBX preserves the scale axis sign for fractional weights.
    if weight == 0.0 {
        1.0
    } else if weight == 1.0 || value == 1.0 {
        value
    } else {
        value.abs().powf(weight).copysign(value)
    }
}
