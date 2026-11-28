use baozi_core::AnimationInterpolation;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::invalid;

use super::{
    TimeRange,
    curve::{Curve, Key, Segment},
};

/// A knot stores the exact value and both one-sided limits. They differ on FBX holds.
#[derive(Clone, Copy)]
pub(super) struct Knot {
    tick: i64,
    pub(super) value: f64,
    incoming: Edge,
    outgoing: Edge,
    cubic: bool,
}

#[derive(Clone, Copy)]
struct Edge {
    value: f64,
    slope: f64,
}

impl Knot {
    fn flat(tick: i64, value: f64) -> Self {
        let edge = Edge { value, slope: 0.0 };
        Self {
            tick,
            value,
            incoming: edge,
            outgoing: edge,
            cubic: false,
        }
    }

    pub(super) fn rows(self, interpolation: AnimationInterpolation) -> ([f64; 3], usize) {
        if interpolation == AnimationInterpolation::CubicSpline {
            ([self.incoming.slope, self.value, self.outgoing.slope], 3)
        } else {
            ([self.value, 0.0, 0.0], 1)
        }
    }
}

pub(super) enum Signal {
    Constant(f64),
    Spline(Vec<Knot>),
}

impl Signal {
    pub(super) fn read(
        curve: Option<&Curve>,
        default: f64,
        range: TimeRange,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let keys = curve.map_or(&[][..], |curve| curve.keys.as_slice());
        let first = match keys {
            [] => return Ok(Self::Constant(default)),
            [key] => return Ok(Self::Constant(key.value)),
            [first, ..] => first,
        };
        let last = &keys[keys.len() - 1];
        if range.end <= first.tick {
            return Ok(Self::Constant(first.value));
        }
        if range.start >= last.tick {
            return Ok(Self::Constant(last.value));
        }
        let first_inside = keys.partition_point(|key| key.tick <= range.start);
        let after_inside = keys
            .partition_point(|key| key.tick < range.end)
            .max(first_inside);
        let inside = &keys[first_inside..after_inside];
        let mut knots = budget.array(add_count(inside.len(), 2)?, "FBX clipped curve knots")?;
        knots.push(curve_at(keys, range.start, range));
        for key in inside {
            context.check_cancelled()?;
            knots.push(curve_at(keys, key.tick, range));
        }
        if range.end != range.start {
            knots.push(curve_at(keys, range.end, range));
        }
        if knots.len() == 1 {
            return Ok(Self::Constant(knots[0].value));
        }
        Ok(Self::Spline(knots))
    }

    pub(super) fn blend(
        self,
        other: Self,
        weights: [f64; 2],
        range: TimeRange,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut result = match (self, other) {
            (Self::Constant(x), Self::Constant(y)) => {
                Self::Constant(weights[0] * x + weights[1] * y)
            }
            (Self::Spline(knots), Self::Constant(value)) => {
                Self::Spline(affine(knots, weights[0], weights[1] * value, context)?)
            }
            (Self::Constant(value), Self::Spline(knots)) => {
                Self::Spline(affine(knots, weights[1], weights[0] * value, context)?)
            }
            (a, b) => {
                let ticks = union([&a, &b], range, budget, context)?;
                let mut knots = budget.array(ticks.len(), "FBX blended curve knots")?;
                for tick in ticks {
                    context.check_cancelled()?;
                    let x = a.at(tick, range);
                    let y = b.at(tick, range);
                    let blend = |a, b| weights[0] * a + weights[1] * b;
                    let edge = |a: Edge, b: Edge| Edge {
                        value: blend(a.value, b.value),
                        slope: blend(a.slope, b.slope),
                    };
                    knots.push(Knot {
                        tick,
                        value: blend(x.value, y.value),
                        incoming: edge(x.incoming, y.incoming),
                        outgoing: edge(x.outgoing, y.outgoing),
                        cubic: x.cubic || y.cubic,
                    });
                }
                Self::Spline(knots)
            }
        };
        if let Self::Spline(knots) = &mut result {
            let first = knots[0].value;
            if knots.windows(2).all(|pair| flat_interval(pair, first)) {
                result = Self::Constant(first);
            }
        }
        Ok(result)
    }

    pub(super) fn at(&self, tick: i64, range: TimeRange) -> Knot {
        let knots = match self {
            Self::Constant(value) => return Knot::flat(tick, *value),
            Self::Spline(knots) => knots,
        };
        match knots.binary_search_by_key(&tick, |key| key.tick) {
            Ok(index) => knots[index],
            Err(index) => {
                let (a, b) = (knots[index - 1], knots[index]);
                interpolate(tick, a, b, range)
            }
        }
    }

    pub(super) fn unchanged(&self, authored: f64) -> bool {
        match self {
            Self::Constant(value) => *value == authored,
            Self::Spline(knots) => knots.windows(2).all(|pair| flat_interval(pair, authored)),
        }
    }

    pub(super) fn polynomial(&self, start: i64, end: i64, range: TimeRange) -> [f64; 4] {
        let a = self.at(start, range);
        let b = self.at(end, range);
        polynomial(a.outgoing, b.incoming, range.seconds(start, end), a.cubic)
    }
}

fn flat_interval(pair: &[Knot], value: f64) -> bool {
    let (left, right) = (pair[0], pair[1]);
    left.value == value
        && right.value == value
        && left.outgoing.value == value
        && right.incoming.value == value
        && left.outgoing.slope == 0.0
        && right.incoming.slope == 0.0
}

fn affine(
    mut knots: Vec<Knot>,
    scale: f64,
    offset: f64,
    context: &ImportContext<'_>,
) -> Result<Vec<Knot>, ImportError> {
    for knot in &mut knots {
        context.check_cancelled()?;
        knot.value = knot.value * scale + offset;
        for edge in [&mut knot.incoming, &mut knot.outgoing] {
            edge.value = edge.value * scale + offset;
            edge.slope *= scale;
        }
    }
    Ok(knots)
}

fn curve_at(keys: &[Key], tick: i64, range: TimeRange) -> Knot {
    match keys.binary_search_by_key(&tick, |key| key.tick) {
        Ok(index) => {
            let key = &keys[index];
            let mut knot = Knot::flat(tick, key.value);
            if index > 0 {
                let (_, incoming) = interval(&keys[index - 1], key, range);
                knot.incoming = incoming;
            }
            if let Some(next) = keys.get(index + 1) {
                let (outgoing, _) = interval(key, next, range);
                knot.outgoing = outgoing;
                knot.cubic = key.segment == Segment::Cubic;
            }
            knot
        }
        Err(0) => Knot::flat(tick, keys[0].value),
        Err(index) if index == keys.len() => Knot::flat(tick, keys[index - 1].value),
        Err(index) => {
            let (left, right) = (&keys[index - 1], &keys[index]);
            let (outgoing, incoming) = interval(left, right, range);
            let mut a = Knot::flat(left.tick, left.value);
            let mut b = Knot::flat(right.tick, right.value);
            a.outgoing = outgoing;
            a.cubic = left.segment == Segment::Cubic;
            b.incoming = incoming;
            interpolate(tick, a, b, range)
        }
    }
}

fn interval(left: &Key, right: &Key, range: TimeRange) -> (Edge, Edge) {
    match left.segment {
        Segment::Hold | Segment::HoldNext => {
            let value = if left.segment == Segment::Hold {
                left.value
            } else {
                right.value
            };
            let edge = Edge { value, slope: 0.0 };
            (edge, edge)
        }
        Segment::Linear => {
            let slope = (right.value - left.value) / range.seconds(left.tick, right.tick);
            (
                Edge {
                    value: left.value,
                    slope,
                },
                Edge {
                    value: right.value,
                    slope,
                },
            )
        }
        Segment::Cubic => (
            Edge {
                value: left.value,
                slope: left.outgoing,
            },
            Edge {
                value: right.value,
                slope: right.incoming,
            },
        ),
    }
}

fn interpolate(tick: i64, a: Knot, b: Knot, range: TimeRange) -> Knot {
    let duration = range.seconds(a.tick, b.tick);
    let t = range.seconds(a.tick, tick) / duration;
    // Evaluate the same cubic and its derivative when another axis or layer splits it.
    let [c0, c1, c2, c3] = polynomial(a.outgoing, b.incoming, duration, a.cubic);
    let edge = Edge {
        value: c0 + t * (c1 + t * (c2 + t * c3)),
        slope: (c1 + t * (2.0 * c2 + t * 3.0 * c3)) / duration,
    };
    Knot {
        tick,
        value: edge.value,
        incoming: edge,
        outgoing: edge,
        cubic: a.cubic,
    }
}

fn polynomial(left: Edge, right: Edge, duration: f64, cubic: bool) -> [f64; 4] {
    let delta = right.value - left.value;
    if cubic {
        let d0 = left.slope * duration;
        let d1 = right.slope * duration;
        [
            left.value,
            d0,
            3.0 * delta - 2.0 * d0 - d1,
            d0 + d1 - 2.0 * delta,
        ]
    } else {
        [left.value, delta, 0.0, 0.0]
    }
}

#[derive(Default)]
pub(super) struct Shape {
    jump_before: bool,
    jump_after: bool,
    smooth: bool,
    cubic: bool,
}

impl Shape {
    pub(super) fn include(
        &mut self,
        signal: &Signal,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if let Signal::Spline(knots) = signal {
            for pair in knots.windows(2) {
                context.check_cancelled()?;
                let (left, right) = (pair[0], pair[1]);
                self.jump_before |= right.incoming.value != right.value;
                self.jump_after |= left.outgoing.value != left.value;
                let varying = left.outgoing.value != right.incoming.value
                    || left.outgoing.slope != 0.0
                    || right.incoming.slope != 0.0;
                self.smooth |= varying;
                self.cubic |= varying && left.cubic;
            }
        }
        Ok(())
    }

    pub(super) fn interpolation(&self) -> Result<AnimationInterpolation, &'static str> {
        if self.jump_after {
            Err("constant-next key jumps")
        } else if self.jump_before && self.smooth {
            Err("mixed jumps and continuous segments")
        } else if self.cubic {
            Ok(AnimationInterpolation::CubicSpline)
        } else if self.smooth {
            Ok(AnimationInterpolation::Linear)
        } else {
            Ok(AnimationInterpolation::Step)
        }
    }
}

pub(super) fn union<'a>(
    signals: impl IntoIterator<Item = &'a Signal> + Clone,
    range: TimeRange,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Vec<i64>, ImportError> {
    let mut count = 2;
    for signal in signals.clone() {
        context.check_cancelled()?;
        if let Signal::Spline(knots) = signal {
            count = add_count(count, knots.len())?;
        }
    }
    let mut ticks = budget.array(count, "FBX animation timeline")?;
    ticks.extend([range.start, range.end]);
    for signal in signals {
        if let Signal::Spline(knots) = signal {
            for knot in knots {
                context.check_cancelled()?;
                ticks.push(knot.tick);
            }
        }
    }
    context.check_cancelled()?;
    ticks.sort_unstable();
    ticks.dedup();
    context.check_cancelled()?;
    Ok(ticks)
}

fn add_count(a: usize, b: usize) -> Result<usize, ImportError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("animation timeline count overflow"))
}

pub(super) fn narrow(value: f64) -> Result<f32, ImportError> {
    let value = value as f32;
    value
        .is_finite()
        .then_some(value)
        .ok_or_else(|| invalid("animation sample or tangent exceeds the finite f32 range"))
}
