use baozi_import::{DecodeBudget, ImportContext, ImportError, util::alloc::try_reserve_exact};

use super::{
    Edge, Knot, Signal, TimeRange, add_count, evaluate,
    weighted::{Bezier, MAX_ERROR},
};
use crate::animation::curve::{Curve, Extrapolation, Key, Segment, UNWEIGHTED};

pub(super) fn read(
    curve: &Curve,
    first: &Key,
    last: &Key,
    range: TimeRange,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Signal, ImportError> {
    let profile = Profile {
        curve,
        first,
        last,
        period: ticks_between(first.tick, last.tick),
    };
    let initial = profile.value(range.start, range)?;
    if range.start == range.end {
        return Ok(Signal::Constant(initial));
    }
    if let Section::Tail { end, edge, .. } = profile.section(range.start, Side::After)
        && end >= i128::from(range.end)
        && edge.slope == 0.0
        && initial == edge.value
        && profile.value(range.end, range)? == edge.value
    {
        return Ok(Signal::Constant(edge.value));
    }

    let repeats = profile.visible_repetitions(range);
    let inside = curve.keys.partition_point(|key| key.tick < range.end)
        - curve.keys.partition_point(|key| key.tick <= range.start);
    if repeats != 0 {
        // Reject excessive expansion before walking it, including single-tick periods.
        let count = (repeats + inside as i128 + 2).min((usize::MAX / size_of::<Knot>()) as i128);
        budget.check_array::<Knot>(count as usize)?;
    }
    let mut knots = budget.array(add_count(inside, 2)?, "FBX clipped curve knots")?;
    knots.push(Knot::flat(range.start, initial));
    let mut output = Baker {
        knots,
        range,
        budget,
        context,
    };
    let mut start = range.start;
    while start < range.end {
        output.context.check_cancelled()?;
        let span = profile.after(start, range)?;
        let end = span.end.min(i128::from(range.end)) as i64;
        let value = profile.value(end, range)?;
        output.span(&span, start, end, value, repeats != 0)?;
        start = end;
    }
    Ok(Signal::Spline(output.knots))
}

struct Profile<'a> {
    curve: &'a Curve,
    first: &'a Key,
    last: &'a Key,
    period: i128,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Exact,
    After,
}

enum Section {
    Tail { end: i128, origin: i128, edge: Edge },
    Playback { origin: i128, reversed: bool },
}

impl Profile<'_> {
    fn section(&self, tick: i64, side: Side) -> Section {
        let pre = tick < self.first.tick;
        if !pre && (tick < self.last.tick || (tick == self.last.tick && side == Side::Exact)) {
            return Section::Playback {
                origin: i128::from(self.first.tick),
                reversed: false,
            };
        }

        let (key, mode, end) = if pre {
            (self.first, self.curve.pre, i128::from(self.first.tick))
        } else {
            (self.last, self.curve.post, i128::from(i64::MAX))
        };
        let origin = i128::from(key.tick);
        let tail = |end, value, slope| Section::Tail {
            end,
            origin,
            edge: Edge { value, slope },
        };
        match mode {
            Extrapolation::Linear => tail(
                end,
                key.value,
                if pre { key.outgoing } else { key.incoming },
            ),
            Extrapolation::Repeat { count: Some(0), .. }
            | Extrapolation::Clamp
            | Extrapolation::Unsupported => tail(end, key.value, 0.0),
            Extrapolation::Repeat { mirrored, count } => {
                let distance = ticks_between(key.tick, tick).abs();
                // At a pre-cycle boundary the exact value comes from the period
                // to the left, while the next interval comes from the one to the right.
                let toward_clip = i128::from(pre && side == Side::After);
                let index = (distance - toward_clip) / self.period;
                if let Some(count) = count.map(i128::from)
                    && index >= count
                {
                    let end = if pre {
                        origin - count * self.period
                    } else {
                        end
                    };
                    let terminal = if mirrored && count % 2 == 1 {
                        if pre { self.last } else { self.first }
                    } else {
                        key
                    };
                    return tail(end, terminal.value, 0.0);
                }
                let origin = if pre {
                    origin - (index + 1) * self.period
                } else {
                    origin + index * self.period
                };
                Section::Playback {
                    origin,
                    reversed: mirrored && index % 2 == 0,
                }
            }
        }
    }

    fn visible_repetitions(&self, range: TimeRange) -> i128 {
        [
            (
                self.curve.pre,
                ticks_between(range.end, self.first.tick),
                ticks_between(range.start, self.first.tick),
            ),
            (
                self.curve.post,
                ticks_between(self.last.tick, range.start),
                ticks_between(self.last.tick, range.end),
            ),
        ]
        .into_iter()
        .map(|(mode, near, far)| {
            let Extrapolation::Repeat { count, .. } = mode else {
                return 0;
            };
            let near = near.max(0);
            let far = count.map_or(far, |n| far.min(i128::from(n) * self.period));
            if far <= near {
                0
            } else {
                (far - 1) / self.period - near / self.period + 1
            }
        })
        .sum()
    }

    fn source_tick(&self, tick: i64, origin: i128, reversed: bool) -> i64 {
        let offset = i128::from(tick) - origin;
        if reversed {
            (i128::from(self.last.tick) - offset) as i64
        } else {
            (i128::from(self.first.tick) + offset) as i64
        }
    }

    fn value(&self, tick: i64, range: TimeRange) -> Result<f64, ImportError> {
        match self.section(tick, Side::Exact) {
            Section::Tail { origin, edge, .. } => Ok(linear(origin, edge, tick, range).value),
            Section::Playback { origin, reversed } => {
                let source = self.source_tick(tick, origin, reversed);
                let keys = &self.curve.keys;
                match keys.binary_search_by_key(&source, |key| key.tick) {
                    Ok(index) => Ok(keys[index].value),
                    Err(index) => Ok(self
                        .segment(origin, reversed, index, range)?
                        .at(tick, range)
                        .value),
                }
            }
        }
    }

    fn after(&self, tick: i64, range: TimeRange) -> Result<Span, ImportError> {
        match self.section(tick, Side::After) {
            Section::Tail { end, origin, edge } => Ok(Span {
                start: origin,
                end,
                function: Function::Tail(edge),
            }),
            Section::Playback { origin, reversed } => {
                let source = self.source_tick(tick, origin, reversed);
                let index = self.curve.keys.partition_point(|key| {
                    if reversed {
                        key.tick < source
                    } else {
                        key.tick <= source
                    }
                });
                self.segment(origin, reversed, index, range)
            }
        }
    }

    fn segment(
        &self,
        origin: i128,
        reversed: bool,
        index: usize,
        range: TimeRange,
    ) -> Result<Span, ImportError> {
        let [left, right] = [&self.curve.keys[index - 1], &self.curve.keys[index]];
        let width = ticks_between(left.tick, right.tick);
        let start = origin
            + if reversed {
                ticks_between(right.tick, self.last.tick)
            } else {
                ticks_between(self.first.tick, left.tick)
            };
        let mut values = [left.value, right.value];
        let mut weights = [left.outgoing_weight, right.incoming_weight];
        let mut slopes = [left.outgoing, right.incoming];
        if reversed {
            values.swap(0, 1);
            weights.swap(0, 1);
            slopes = [-slopes[1], -slopes[0]];
        }
        let seconds = range.seconds(left.tick, right.tick);
        let function = match left.segment {
            Segment::Hold | Segment::HoldNext => {
                let value = if left.segment == Segment::Hold {
                    left.value
                } else {
                    right.value
                };
                Function::Tail(Edge { value, slope: 0.0 })
            }
            Segment::Linear => {
                let slope = (values[1] - values[0]) / seconds;
                Function::Spline(values.map(|value| Edge { value, slope }), false)
            }
            Segment::Cubic if weights == [UNWEIGHTED; 2] => Function::Spline(
                [0, 1].map(|i| Edge {
                    value: values[i],
                    slope: slopes[i],
                }),
                true,
            ),
            Segment::Cubic => {
                Function::Weighted(Bezier::new(width, seconds, values, weights, slopes)?)
            }
        };
        Ok(Span {
            start,
            end: start + width,
            function,
        })
    }
}

struct Span {
    start: i128,
    end: i128,
    function: Function,
}

enum Function {
    Tail(Edge),
    Spline([Edge; 2], bool),
    Weighted(Bezier),
}

impl Span {
    fn at(&self, tick: i64, range: TimeRange) -> Edge {
        let elapsed = i128::from(tick) - self.start;
        match self.function {
            Function::Tail(edge) => linear(self.start, edge, tick, range),
            Function::Spline(edges, cubic) => {
                let remaining = self.end - i128::from(tick);
                evaluate(
                    edges,
                    elapsed,
                    remaining,
                    (self.end - self.start) as f64 / range.ticks_per_second,
                    cubic,
                )
            }
            Function::Weighted(ref curve) => Edge {
                value: curve.sample(elapsed).value,
                slope: 0.0,
            },
        }
    }
}

fn linear(origin: i128, edge: Edge, tick: i64, range: TimeRange) -> Edge {
    let elapsed = (i128::from(tick) - origin) as f64 / range.ticks_per_second;
    Edge {
        value: edge.value + elapsed * edge.slope,
        slope: edge.slope,
    }
}

fn ticks_between(start: i64, end: i64) -> i128 {
    i128::from(end) - i128::from(start)
}

struct Baker<'a, 'io> {
    knots: Vec<Knot>,
    range: TimeRange,
    budget: &'a DecodeBudget,
    context: &'a mut ImportContext<'io>,
}

impl Baker<'_, '_> {
    fn span(
        &mut self,
        span: &Span,
        start: i64,
        end: i64,
        value: f64,
        bridge_jumps: bool,
    ) -> Result<(), ImportError> {
        let left = span.at(start, self.range);
        let right = span.at(end, self.range);
        let mut a = start;
        let mut b = end;
        if bridge_jumps {
            let start_value = self.knots.last().expect("initial knot").value;
            if start_value != left.value {
                a = self.adjacent(start, end).unwrap_or(end);
            }
            if value != right.value {
                b = self.adjacent(end, start).unwrap_or(start);
            }
            if a > b || a == end || b == start {
                return self.bridge(end, value);
            }
            if a > start {
                self.bridge(a, span.at(a, self.range).value)?;
            }
        }
        if a < b {
            let value = if b == end {
                value
            } else {
                span.at(b, self.range).value
            };
            if let Function::Weighted(curve) = &span.function {
                let sample = |tick| curve.sample(i128::from(tick) - span.start);
                self.weighted(curve, span.start, [a, b], [sample(a), sample(b)])?;
            } else {
                let edges = [a, b].map(|tick| span.at(tick, self.range));
                self.append(
                    b,
                    value,
                    edges,
                    matches!(span.function, Function::Spline(_, true)),
                )?;
            }
        }
        if b < end {
            self.bridge(end, value)?;
        }
        Ok(())
    }

    fn weighted(
        &mut self,
        curve: &Bezier,
        origin: i128,
        [start, end]: [i64; 2],
        samples: [super::weighted::Sample; 2],
    ) -> Result<(), ImportError> {
        self.context.check_cancelled()?;
        let (edges, accurate) = curve.fit(ticks_between(start, end), samples);
        if accurate {
            return self.append(end, samples[1].value, edges, true);
        }
        let Some(mid) = self.split(start, end) else {
            let delta = (samples[1].value - samples[0].value).abs();
            if delta > MAX_ERROR * curve.value_scale(samples) {
                self.context.recover(
                    "fbx.animation_channel",
                    "FBX weighted tangent needs samples closer than the available tick precision",
                    None,
                )?;
            }
            return self.append(end, samples[1].value, edges, true);
        };
        let sample = curve.sample(i128::from(mid) - origin);
        self.weighted(curve, origin, [start, mid], [samples[0], sample])?;
        self.weighted(curve, origin, [mid, end], [sample, samples[1]])
    }

    fn time(&self, tick: i64) -> f64 {
        self.range.seconds(self.range.start, tick)
    }

    fn split(&self, start: i64, end: i64) -> Option<i64> {
        let tick = start.midpoint(end);
        let time = self.time(tick);
        if self.time(start) < time && time < self.time(end) {
            Some(tick)
        } else {
            self.adjacent(start, end)
        }
    }

    fn adjacent(&self, from: i64, to: i64) -> Option<i64> {
        let time = self.time(from);
        let other = self.time(to);
        let next = if from < to { from + 1 } else { from - 1 };
        let tick = if self.time(next) == time {
            // Near the end of a very long clip, several adjacent ticks can
            // round to the same relative f64 timestamp.
            let (mut a, mut b) = (from, to);
            while ticks_between(a, b).abs() > 1 {
                let mid = a.midpoint(b);
                if self.time(mid) == time {
                    a = mid;
                } else {
                    b = mid;
                }
            }
            b
        } else {
            next
        };
        (self.time(tick) != time && self.time(tick) != other).then_some(tick)
    }

    fn bridge(&mut self, end: i64, value: f64) -> Result<(), ImportError> {
        let start = self.knots.last().expect("initial knot").value;
        // Bound a discontinuity to the closest distinct timestamps. Flat
        // tangents avoid overflowing f32 when the jump is large and time is short.
        let edges = [start, value].map(|value| Edge { value, slope: 0.0 });
        self.append(end, value, edges, true)
    }

    fn append(
        &mut self,
        tick: i64,
        value: f64,
        [outgoing, incoming]: [Edge; 2],
        cubic: bool,
    ) -> Result<(), ImportError> {
        let last = self.knots.last_mut().expect("initial knot");
        last.outgoing = outgoing;
        last.cubic = cubic;
        let mut knot = Knot::flat(tick, value);
        knot.incoming = incoming;
        if self.knots.len() == self.knots.capacity() {
            let additional = self.knots.capacity().max(4);
            self.budget
                .charge_arrays(&[(additional, size_of::<Knot>())])?;
            try_reserve_exact(&mut self.knots, additional, "FBX curve knots")?;
        }
        self.knots.push(knot);
        Ok(())
    }
}
