use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    invalid,
    tree::{Array, ArrayEncoding, FbxNode, FbxProperty, numeric_tokens},
};

use super::TimeRange;

const CONSTANT: u32 = 0x2;
const CUBIC: u32 = 0x8;
const CONSTANT_NEXT: u32 = 0x100;
const TCB: u32 = 0x200;
const USER: u32 = 0x400;
const CLAMP: u32 = 0x1000;
const TIME_INDEPENDENT: u32 = 0x2000;
const CLAMP_PROGRESSIVE: u32 = 0x4000;
const WEIGHTED_RIGHT: u32 = 0x0100_0000;
const WEIGHTED_NEXT_LEFT: u32 = 0x0200_0000;
pub(super) const UNWEIGHTED: f64 = 1.0 / 3.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Segment {
    Hold,
    HoldNext,
    Linear,
    Cubic,
}

pub(super) struct Key {
    pub(super) tick: i64,
    pub(super) value: f64,
    pub(super) incoming: f64,
    pub(super) outgoing: f64,
    pub(super) segment: Segment,
    pub(super) incoming_weight: f64,
    pub(super) outgoing_weight: f64,
}

#[derive(Clone, Copy)]
pub(super) enum Extrapolation {
    Clamp,
    Linear,
    Repeat { mirrored: bool, count: Option<i64> },
    Unsupported,
}

pub(super) struct Curve {
    pub(super) keys: Vec<Key>,
    pub(super) pre: Extrapolation,
    pub(super) post: Extrapolation,
}

impl Curve {
    pub(super) fn read(
        element: &FbxNode<'_>,
        version: u32,
        ticks_per_second: f64,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let times = element
            .child("KeyTime")
            .map(|node| node.integers(budget, context))
            .transpose()?
            .unwrap_or_default();
        let values = element
            .child("KeyValueFloat")
            .map(|node| node.floats(budget, context))
            .transpose()?
            .unwrap_or_default();
        if times.len() != values.len() || times.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid(
                "animation key arrays must be parallel with strictly increasing KeyTime",
            ));
        }
        let attrs = Attributes::read(element, version, times.len(), budget, context)?;
        let mut keys = budget.array(times.len(), "FBX curve keys")?;
        let mut previous_tangent = Tangent {
            slope: 0.0,
            weight: UNWEIGHTED,
        };
        for (index, (flags, data)) in attrs.rows(times.len()).enumerate() {
            context.check_cancelled()?;
            let tick = times[index];
            let value = values[index];
            let neighbor = |index: usize| {
                let elapsed = super::seconds_between(tick, times[index], ticks_per_second);
                (elapsed, values[index] - value)
            };
            let before = index.checked_sub(1).map(neighbor);
            let after = (index + 1 < times.len()).then(|| neighbor(index + 1));
            let mut incoming = previous_tangent;
            let mut outgoing = Tangent {
                slope: 0.0,
                weight: UNWEIGHTED,
            };
            let mut next = outgoing;
            let segment = if flags & CONSTANT != 0 {
                if flags & CONSTANT_NEXT != 0 {
                    Segment::HoldNext
                } else {
                    Segment::Hold
                }
            } else if flags & CUBIC != 0 {
                let right = f64::from(f32::from_bits(data[0]));
                let next_left = f64::from(f32::from_bits(data[1]));
                outgoing.weight = weight(data[2] & 0xffff, flags & WEIGHTED_RIGHT != 0);
                next.weight = weight(data[2] >> 16, flags & WEIGHTED_NEXT_LEFT != 0);
                if !right.is_finite() || !next_left.is_finite() {
                    return Err(invalid("non-finite FBX animation tangent"));
                }
                if flags & TCB != 0 {
                    let bias = f64::from(f32::from_bits(data[2]));
                    if !bias.is_finite() {
                        return Err(invalid("non-finite FBX animation tangent bias"));
                    }
                    [incoming.slope, outgoing.slope] = tcb(before, after, right, next_left, bias);
                    outgoing.weight = UNWEIGHTED;
                    next.weight = UNWEIGHTED;
                } else {
                    next.slope = next_left;
                    outgoing.slope = right;
                    if flags & USER == 0 {
                        let left_bias = if (incoming.slope + right).abs() <= 0.0001 {
                            right
                        } else {
                            -incoming.slope
                        };
                        incoming.slope = auto(
                            before,
                            after,
                            incoming.weight,
                            outgoing.weight,
                            left_bias,
                            flags,
                        );
                        outgoing.slope = auto(
                            before,
                            after,
                            incoming.weight,
                            outgoing.weight,
                            right,
                            flags,
                        );
                        if after.is_none() {
                            outgoing.slope = incoming.slope;
                        } else if before.is_none() {
                            incoming.slope = outgoing.slope;
                        }
                    }
                }
                Segment::Cubic
            } else {
                outgoing.slope = after.map_or(0.0, secant);
                next.slope = outgoing.slope;
                Segment::Linear
            };
            keys.push(Key {
                tick,
                value,
                incoming: incoming.slope,
                outgoing: outgoing.slope,
                segment,
                incoming_weight: incoming.weight,
                outgoing_weight: outgoing.weight,
            });
            previous_tangent = next;
        }
        Ok(Self {
            keys,
            pre: extrapolation(element, "Pre-Extrapolation"),
            post: extrapolation(element, "Post-Extrapolation"),
        })
    }

    pub(super) fn unsupported(
        &self,
        range: TimeRange,
        context: &ImportContext<'_>,
    ) -> Result<Option<&'static str>, ImportError> {
        context.check_cancelled()?;
        if self.keys.len() < 2 {
            return Ok(None);
        }
        let first = &self.keys[0];
        let last = &self.keys[self.keys.len() - 1];
        if (matches!(self.pre, Extrapolation::Unsupported) && range.start < first.tick)
            || (matches!(self.post, Extrapolation::Unsupported) && range.end > last.tick)
        {
            return Ok(Some("unsupported extrapolation mode"));
        }
        Ok(None)
    }
}

#[derive(Clone, Copy)]
struct Tangent {
    slope: f64,
    weight: f64,
}

fn extrapolation(element: &FbxNode<'_>, name: &str) -> Extrapolation {
    let Some(mode) = element.child(name) else {
        return Extrapolation::Clamp;
    };
    let Some(kind) = mode.child("Type") else {
        return Extrapolation::Clamp;
    };
    let code = kind.integer(0).and_then(|value| u8::try_from(value).ok());
    let code = code.or_else(|| match kind.text(0)?.as_bytes() {
        [code] => Some(*code),
        _ => None,
    });
    match code {
        Some(b'C') => Extrapolation::Clamp,
        Some(b'K') => Extrapolation::Linear,
        Some(code @ (b'R' | b'M')) => Extrapolation::Repeat {
            mirrored: code == b'M',
            count: mode
                .child("Repetition")
                .and_then(|node| node.integer(0))
                .filter(|&count| count >= 0),
        },
        _ => Extrapolation::Unsupported,
    }
}

fn weight(bits: u32, weighted: bool) -> f64 {
    if weighted {
        f64::from(bits) / 10_000.0
    } else {
        UNWEIGHTED
    }
}

fn secant((duration, delta): (f64, f64)) -> f64 {
    delta / duration
}

fn tcb(
    before: Option<(f64, f64)>,
    after: Option<(f64, f64)>,
    tension: f64,
    continuity: f64,
    bias: f64,
) -> [f64; 2] {
    let factor = if before.is_none() || after.is_none() {
        1.0
    } else {
        0.5
    };
    let left = factor * (1.0 - tension) * (1.0 + bias) * before.map_or(0.0, secant);
    let right = factor * (1.0 - tension) * (1.0 - bias) * after.map_or(0.0, secant);
    [
        left * (1.0 - continuity) + right * (1.0 + continuity),
        left * (1.0 + continuity) + right * (1.0 - continuity),
    ]
}

fn auto(
    before: Option<(f64, f64)>,
    after: Option<(f64, f64)>,
    left_weight: f64,
    right_weight: f64,
    bias: f64,
    flags: u32,
) -> f64 {
    let time_dependent = flags & TIME_INDEPENDENT == 0;
    let clamp = flags & CLAMP != 0;
    let progressive = flags & CLAMP_PROGRESSIVE != 0;
    let (Some((left_time, left_delta)), Some((right_time, right_delta))) = (before, after) else {
        let Some((duration, delta)) = before.or(after) else {
            return 0.0;
        };
        if progressive || (clamp && delta == 0.0) {
            return 0.0;
        }
        return delta / duration
            + if time_dependent {
                absolute_bias(bias, bias)
            } else {
                0.0
            };
    };
    if clamp && (left_delta == 0.0 || right_delta == 0.0) {
        return 0.0;
    }

    let span = right_time - left_time;
    let left_slope = left_delta / left_time;
    let right_slope = right_delta / right_time;
    let mut slope = (right_delta - left_delta) / span;
    if time_dependent {
        let fraction = -left_time / span;
        slope = 0.5 * (slope + left_slope * (1.0 - fraction) + right_slope * fraction);
        let bias_weight = bias.abs() * 0.01;
        if bias_weight > 0.0001 {
            let target = if bias > 0.0 { right_slope } else { left_slope };
            let delta = target - slope;
            slope += delta * bias_weight
                + absolute_bias(bias, if delta.abs() > 0.00001 { delta } else { bias });
        }
    }
    if progressive {
        let sign = slope.signum();
        let max_left = if left_weight > 0.0 {
            (sign * left_slope / left_weight).max(0.0)
        } else {
            0.0
        };
        let max_right = if right_weight > 0.0 {
            (sign * right_slope / right_weight).max(0.0)
        } else {
            0.0
        };
        slope = sign * slope.abs().min(max_left).min(max_right);
    }
    slope
}

fn absolute_bias(bias: f64, direction: f64) -> f64 {
    40.0 * (bias.abs() * 0.01 - 5.0).max(0.0).powi(2) * direction.signum()
}

struct Attributes {
    flags: Vec<i64>,
    data: Vec<u32>,
    runs: Vec<i64>,
}

impl Attributes {
    fn read(
        element: &FbxNode<'_>,
        version: u32,
        count: usize,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let flags = element
            .child("KeyAttrFlags")
            .map(|node| node.integers(budget, context))
            .transpose()?
            .unwrap_or_default();
        let runs = element
            .child("KeyAttrRefCount")
            .map(|node| node.integers(budget, context))
            .transpose()?
            .unwrap_or_default();
        let data = element
            .child("KeyAttrDataFloat")
            .map(|node| read_data(node, version, budget, context))
            .transpose()?
            .unwrap_or_default();
        let mut expanded = 0usize;
        for &run in &runs {
            context.check_cancelled()?;
            expanded = usize::try_from(run)
                .ok()
                .filter(|&run| run != 0)
                .and_then(|run| expanded.checked_add(run))
                .ok_or_else(|| invalid("invalid animation key attribute run"))?;
        }
        let width = flags
            .len()
            .checked_mul(4)
            .ok_or_else(|| invalid("animation key attribute count overflow"))?;
        if (!runs.is_empty() && (runs.len() != flags.len() || expanded != count))
            || (runs.is_empty() && !flags.is_empty() && flags.len() != count)
            || (!data.is_empty() && data.len() != width)
            || (data.is_empty() && flags.iter().any(|&flag| flag as u32 & CUBIC != 0))
            || flags.iter().any(|&flag| as_bits(flag).is_none())
        {
            return Err(invalid(
                "animation KeyAttrFlags, KeyAttrDataFloat and KeyAttrRefCount disagree",
            ));
        }
        Ok(Self { flags, data, runs })
    }

    fn rows(&self, count: usize) -> impl Iterator<Item = (u32, [u32; 4])> + '_ {
        let mut row = 0;
        let mut remaining = self.runs.first().copied().unwrap_or(1);
        (0..count).map(move |_| {
            let flags = self.flags.get(row).copied().unwrap_or(0) as u32;
            let data = if self.data.is_empty() {
                [0; 4]
            } else {
                [0, 1, 2, 3].map(|i| self.data[row * 4 + i])
            };
            remaining -= 1;
            if remaining == 0 {
                row += 1;
                remaining = self.runs.get(row).copied().unwrap_or(1);
            }
            (flags, data)
        })
    }
}

fn as_bits(value: i64) -> Option<u32> {
    i32::try_from(value)
        .map(|value| value as u32)
        .or_else(|_| u32::try_from(value))
        .ok()
}

fn read_data(
    node: &FbxNode<'_>,
    version: u32,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Vec<u32>, ImportError> {
    let count = node.numeric_len();
    let mut output = budget.array(count, "FBX animation attributes")?;
    match node.properties.as_slice() {
        [
            FbxProperty::Array(Array::Binary {
                encoding: ArrayEncoding::F32 | ArrayEncoding::I32,
                bytes,
                big_endian,
                ..
            }),
        ] => {
            if count.checked_mul(4) != Some(bytes.len()) {
                return Err(invalid("animation attribute byte count mismatch"));
            }
            // Packed weights and velocities use all 32 bits, including float NaN encodings.
            for &chunk in bytes.as_chunks::<4>().0 {
                context.check_cancelled()?;
                output.push(if *big_endian {
                    u32::from_be_bytes(chunk)
                } else {
                    u32::from_le_bytes(chunk)
                });
            }
        }
        [FbxProperty::Array(Array::Ascii { numbers, .. })] => {
            let integer_bits = version >= 7200;
            for token in numeric_tokens(numbers) {
                context.check_cancelled()?;
                if output.len() == count {
                    return Err(invalid("animation attribute array count mismatch"));
                }
                // 7.2+ ASCII stores the underlying int32 bits, while 7.1 writes floats.
                let bits = if integer_bits {
                    token.parse().ok().and_then(as_bits)
                } else {
                    token.parse::<f32>().ok().map(f32::to_bits)
                };
                output.push(bits.ok_or_else(|| invalid("invalid animation attribute"))?);
            }
        }
        _ => {
            for value in node.floats(budget, context)? {
                output.push((value as f32).to_bits());
            }
        }
    }
    if output.len() != count {
        return Err(invalid("animation attribute array count mismatch"));
    }
    Ok(output)
}
