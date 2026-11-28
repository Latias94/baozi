use std::collections::HashMap;

use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    fragment, invalid, push, reserve_map,
    source::{self, Source},
    xml::Document,
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Shape {
    Constant,
    Step,
    Linear,
    Cubic,
}

impl Shape {
    pub(super) fn merge(self, other: Self) -> Result<Self, ImportError> {
        match (self, other) {
            (Self::Constant, value) | (value, Self::Constant) => Ok(value),
            (Self::Step, Self::Step) => Ok(Self::Step),
            (Self::Step, _) | (_, Self::Step) => Err(invalid(
                "a changing STEP segment and continuous interpolation share an animation property",
            )),
            (Self::Cubic, _) | (_, Self::Cubic) => Ok(Self::Cubic),
            (Self::Linear, Self::Linear) => Ok(Self::Linear),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Knot {
    pub(super) value: f64,
    pub(super) incoming: f64,
    pub(super) outgoing: f64,
}

struct Segment {
    shape: Shape,
    changes: bool,
}

pub(super) struct Curve {
    pub(super) times: Vec<f64>,
    pub(super) width: usize,
    output: usize,
    tangents: Option<[usize; 2]>,
    segments: Vec<Segment>,
}

pub(super) struct Samplers<'a> {
    doc: &'a Document<'a>,
    pub(super) curves: Vec<Curve>,
    pub(super) sources: Vec<Source<'a>>,
    sampler_ids: HashMap<&'a str, Result<usize, ImportError>>,
    source_ids: HashMap<&'a str, Result<usize, ImportError>>,
}

impl<'a> Samplers<'a> {
    pub(super) fn new(doc: &'a Document<'a>) -> Self {
        Self {
            doc,
            curves: Vec::new(),
            sources: Vec::new(),
            sampler_ids: HashMap::new(),
            source_ids: HashMap::new(),
        }
    }

    pub(super) fn lookup(
        &mut self,
        url: &'a str,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<usize, ImportError> {
        let id = fragment(url)?;
        if let Some(result) = self.sampler_ids.get(id) {
            return result.clone();
        }
        let result = self.read_curve(id, budget, ctx).and_then(|curve| {
            let index = self.curves.len();
            push(&mut self.curves, curve, ctx)?;
            Ok(index)
        });
        reserve_map(
            &mut self.sampler_ids,
            budget,
            "COLLADA animation sampler IDs",
        )?;
        self.sampler_ids.insert(id, result.clone());
        result
    }

    fn source(
        &mut self,
        id: &'a str,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<usize, ImportError> {
        if let Some(result) = self.source_ids.get(id) {
            return result.clone();
        }
        let result = (|| {
            let element = self
                .doc
                .get(id)
                .ok_or_else(|| invalid(format_args!("animation source #{id} does not exist")))?;
            let decoded = source::read_with(element, budget, ctx, |id| self.doc.get(id))?;
            let index = self.sources.len();
            push(&mut self.sources, decoded, ctx)?;
            Ok(index)
        })();
        reserve_map(&mut self.source_ids, budget, "COLLADA animation source IDs")?;
        self.source_ids.insert(id, result.clone());
        result
    }

    fn read_curve(
        &mut self,
        id: &'a str,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Curve, ImportError> {
        let sampler = self
            .doc
            .get(id)
            .filter(|element| element.name() == "sampler")
            .ok_or_else(|| invalid(format_args!("animation sampler #{id} does not exist")))?;
        let mut inputs = [None; 5];
        for input in sampler.children_named("input") {
            ctx.check_cancelled()?;
            let slot = match input.attr("semantic") {
                Some("INPUT") => &mut inputs[0],
                Some("OUTPUT") => &mut inputs[1],
                Some("INTERPOLATION") => &mut inputs[2],
                Some("IN_TANGENT") => &mut inputs[3],
                Some("OUT_TANGENT") => &mut inputs[4],
                _ => continue,
            };
            let source = input
                .attr("source")
                .ok_or_else(|| invalid("animation sampler input requires a source"))?;
            if slot.replace(fragment(source)?).is_some() {
                return Err(invalid("duplicate animation sampler input semantic"));
            }
        }
        let [Some(time), Some(output), interpolation, incoming, outgoing] = inputs else {
            return Err(invalid("animation sampler requires INPUT and OUTPUT"));
        };
        let time = self.source(time, budget, ctx)?;
        let output = self.source(output, budget, ctx)?;
        let interpolation = interpolation
            .map(|id| self.source(id, budget, ctx))
            .transpose()?;
        let times = &self.sources[time];
        let count = times.count();
        let time_lane = scalar_lane(times, "TIME")?;
        let mut keys: Vec<f64> = budget.array(count, "COLLADA animation timestamps")?;
        for row in 0..count {
            ctx.check_cancelled()?;
            let time = times.float_row(row)?[time_lane];
            if keys
                .last()
                .is_some_and(|&last| time <= last || !(time - last).is_finite())
            {
                return Err(invalid("animation key times must be strictly increasing"));
            }
            keys.push(time);
        }
        let values = &self.sources[output];
        if keys.is_empty() || values.count() != count || values.width() == 0 {
            return Err(invalid(
                "animation sampler OUTPUT does not match INPUT rows",
            ));
        }
        values.float_row(0)?;
        let width = values.width();

        let segment_count = count - 1;
        let mut segments = budget.array(segment_count, "COLLADA animation segments")?;
        if let Some(index) = interpolation {
            let source = &self.sources[index];
            let rows = segment_count.max(1);
            if source.count() != count && source.count() != rows {
                return Err(invalid("animation INTERPOLATION does not match INPUT rows"));
            }
            let lane = scalar_lane(source, "INTERPOLATION")?;
            for row in 0..rows {
                ctx.check_cancelled()?;
                let shape = match source.name_row(row)?[lane] {
                    "LINEAR" => Shape::Linear,
                    "STEP" => Shape::Step,
                    "BEZIER" => Shape::Cubic,
                    kind => return Err(invalid(format_args!("unsupported {kind} interpolation"))),
                };
                if row < segment_count {
                    segments.push(Segment {
                        shape,
                        changes: false,
                    });
                }
            }
        } else {
            segments.resize_with(segment_count, || Segment {
                shape: Shape::Linear,
                changes: false,
            });
        }

        let tangents = if segments.iter().any(|segment| segment.shape == Shape::Cubic) {
            let (Some(incoming), Some(outgoing)) = (incoming, outgoing) else {
                return Err(invalid("BEZIER requires both IN_TANGENT and OUT_TANGENT"));
            };
            let records = [
                self.source(incoming, budget, ctx)?,
                self.source(outgoing, budget, ctx)?,
            ];
            for index in records {
                let source = &self.sources[index];
                if source.count() != count
                    || (width.checked_add(1) != Some(source.width())
                        && width.checked_mul(2) != Some(source.width()))
                {
                    return Err(invalid(
                        "BEZIER tangent rows require time and value controls",
                    ));
                }
            }
            Some(records)
        } else {
            None
        };

        let values = &self.sources[output];
        for (index, segment) in segments.iter_mut().enumerate() {
            ctx.check_cancelled()?;
            let left = values.float_row(index)?;
            let right = values.float_row(index + 1)?;
            segment.changes = left != right;
            if segment.shape != Shape::Cubic {
                continue;
            }
            let [incoming, outgoing] = tangents.expect("BEZIER has tangent sources");
            let incoming = self.sources[incoming].float_row(index + 1)?;
            let outgoing = self.sources[outgoing].float_row(index)?;
            let [start, end] = [keys[index], keys[index + 1]];
            let dt = end - start;
            for lane in 0..width {
                if lane.is_multiple_of(1024) {
                    ctx.check_cancelled()?;
                }
                let [t1, p1] = control(outgoing, lane, width);
                let [t2, p2] = control(incoming, lane, width);
                // A linear time parameter converts exactly to a per-second Hermite curve.
                // Allow the decimal rounding seen in exported control times.
                if t1 < start
                    || t2 > end
                    || t1 > t2
                    || ((t1 - start) / dt - 1.0 / 3.0).abs() > 1e-5
                    || ((end - t2) / dt - 1.0 / 3.0).abs() > 1e-5
                {
                    return Err(invalid(
                        "BEZIER tangent times must subdivide the interval in thirds",
                    ));
                }
                segment.changes |= left[lane] != p1 || right[lane] != p2;
            }
        }
        Ok(Curve {
            times: keys,
            width,
            output,
            tangents,
            segments,
        })
    }
}

impl Curve {
    pub(super) fn shape(
        &self,
        start: f64,
        end: f64,
        ctx: &ImportContext<'_>,
    ) -> Result<Shape, ImportError> {
        let mut result = Shape::Constant;
        if start == end {
            return Ok(result);
        }
        let first = self
            .times
            .partition_point(|&time| time <= start)
            .saturating_sub(1);
        let last = self
            .times
            .partition_point(|&time| time < end)
            .min(self.segments.len());
        for i in first..last {
            ctx.check_cancelled()?;
            let segment = &self.segments[i];
            let included = segment.shape != Shape::Step || self.times[i + 1] <= end;
            if included && segment.changes {
                result = result.merge(segment.shape)?;
            }
        }
        Ok(result)
    }

    pub(super) fn sample(&self, sources: &[Source<'_>], time: f64, lane: usize) -> Knot {
        let after = self.times.partition_point(|&key| key < time);
        if after == 0 || after == self.times.len() || self.times[after] == time {
            let key = after.min(self.times.len() - 1);
            let mut knot = Knot {
                value: self.value(sources, key, lane),
                ..Knot::default()
            };
            if self.times[key] == time {
                if key > 0 {
                    knot.incoming = self.interval(sources, key - 1, 1.0, lane).incoming;
                }
                if key < self.segments.len() {
                    knot.outgoing = self.interval(sources, key, 0.0, lane).outgoing;
                }
            }
            return knot;
        }
        let key = after - 1;
        let fraction = (time - self.times[key]) / (self.times[after] - self.times[key]);
        self.interval(sources, key, fraction, lane)
    }

    fn value(&self, sources: &[Source<'_>], key: usize, lane: usize) -> f64 {
        sources[self.output]
            .float_row(key)
            .expect("validated animation output")[lane]
    }

    fn interval(&self, sources: &[Source<'_>], key: usize, u: f64, lane: usize) -> Knot {
        let a = self.value(sources, key, lane);
        let segment = &self.segments[key];
        if !segment.changes || segment.shape == Shape::Step {
            return Knot {
                value: a,
                ..Knot::default()
            };
        }
        let b = self.value(sources, key + 1, lane);
        let dt = self.times[key + 1] - self.times[key];
        let (value, slope) = if segment.shape == Shape::Cubic {
            let [incoming, outgoing] = self.tangents.expect("validated animation tangents");
            let left = sources[outgoing]
                .float_row(key)
                .expect("validated tangent row");
            let right = sources[incoming]
                .float_row(key + 1)
                .expect("validated tangent row");
            let a1 = control(left, lane, self.width)[1];
            let b1 = control(right, lane, self.width)[1];
            let [ab, bc, cd] = [lerp(a, a1, u), lerp(a1, b1, u), lerp(b1, b, u)];
            let [left, right] = [lerp(ab, bc, u), lerp(bc, cd, u)];
            (lerp(left, right, u), 3.0 * (right - left) / dt)
        } else {
            (lerp(a, b, u), (b - a) / dt)
        };
        Knot {
            value,
            incoming: slope,
            outgoing: slope,
        }
    }
}

fn scalar_lane(source: &Source<'_>, name: &str) -> Result<usize, ImportError> {
    source
        .lane(name)?
        .or_else(|| (source.width() == 1).then_some(0))
        .ok_or_else(|| {
            invalid(format_args!(
                "animation sampler requires a scalar {name} lane"
            ))
        })
}

fn control(row: &[f64], lane: usize, width: usize) -> [f64; 2] {
    if row.len() == width + 1 {
        [row[0], row[lane + 1]]
    } else {
        [row[2 * lane], row[2 * lane + 1]]
    }
}

pub(super) fn lerp(a: f64, b: f64, fraction: f64) -> f64 {
    if a == b {
        a
    } else {
        a * (1.0 - fraction) + b * fraction
    }
}
