use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, NodeId, Vec3,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{invalid, tree::push};

use super::Stacks;

type ChannelIndex = (usize, usize);

pub(super) struct ScaleTracks {
    indices: Vec<Vec<ChannelIndex>>,
}

impl ScaleTracks {
    pub(super) fn new(
        count: usize,
        stacks: &Stacks<'_, '_, '_>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut indices = Vec::<Vec<ChannelIndex>>::new();
        for (stack_index, stack) in stacks.iter().enumerate() {
            for (channel_index, channel) in stack.channels.iter().enumerate() {
                ctx.check_cancelled()?;
                if let AnimationTarget::NodeScale(node) = channel.target {
                    if indices.is_empty() {
                        indices = budget.array(count, "FBX scale track lookup")?;
                        indices.resize_with(count, Vec::new);
                    }
                    let rows = indices
                        .get_mut(node.index())
                        .ok_or_else(|| invalid("invalid scale target node"))?;
                    push(rows, (stack_index, channel_index), ctx)?;
                }
            }
        }
        Ok(Self { indices })
    }

    fn channels<'a>(
        &'a self,
        node: NodeId,
        stacks: &'a Stacks<'_, '_, '_>,
    ) -> impl Iterator<Item = (usize, &'a AnimationChannel)> {
        self.indices
            .get(node.index())
            .into_iter()
            .flatten()
            .map(|&(clip, track)| (clip, &stacks[clip].channels[track]))
    }

    pub(super) fn uniform(
        &self,
        node: NodeId,
        authored: Vec3,
        stacks: &Stacks<'_, '_, '_>,
        ctx: &ImportContext<'_>,
    ) -> Result<bool, ImportError> {
        if authored.x != authored.y || authored.x != authored.z {
            return Ok(false);
        }
        for (_, channel) in self.channels(node, stacks) {
            let AnimationValues::Vec3(values) = &channel.values else {
                return Ok(false);
            };
            for &[x, y, z] in values {
                ctx.check_cancelled()?;
                if x != y || x != z {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub(super) fn reciprocals(
        &self,
        node: NodeId,
        stacks: &Stacks<'_, '_, '_>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<Vec<(usize, AnimationChannel)>>, ImportError> {
        let mut channels = Vec::new();
        for (index, channel) in self.channels(node, stacks) {
            let Some(channel) = reciprocal(channel, budget, ctx)? else {
                return Ok(None);
            };
            push(&mut channels, (index, channel), ctx)?;
        }
        Ok(Some(channels))
    }
}

pub(super) fn inverse(value: f64) -> Option<f32> {
    let reciprocal = value.recip() as f32;
    (reciprocal.is_finite() && reciprocal != 0.0).then_some(reciprocal)
}

fn reciprocal(
    channel: &AnimationChannel,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Option<AnimationChannel>, ImportError> {
    let AnimationValues::Vec3(values) = &channel.values else {
        return Ok(None);
    };
    let interpolation = channel.interpolation;
    let times = &channel.timestamps;
    let cubic = matches!(
        interpolation,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
    );
    let stride = if cubic { 3 } else { 1 };
    if times.len().checked_mul(stride) != Some(values.len()) {
        return Err(invalid("invalid scale animation row count"));
    }
    let read = |i: usize| f64::from(values[i][0]);
    let mut samples = vec![];
    let Some(&first) = times.first() else {
        return Ok(None);
    };
    let Some(initial) = inverse(read(stride / 2)) else {
        return Ok(None);
    };
    push(&mut samples, (first, initial), ctx)?;
    for (row, pair) in times.windows(2).enumerate() {
        ctx.check_cancelled()?;
        let [start, end] = [pair[0], pair[1]];
        let key = row * stride + stride / 2;
        let a = read(key);
        let b = read(key + stride);
        let Some(inv_b) = inverse(b) else {
            return Ok(None);
        };
        if interpolation == AnimationInterpolation::Step {
            push(&mut samples, (end, inv_b), ctx)?;
            continue;
        }
        let controls = match interpolation {
            AnimationInterpolation::Linear => [a, (2.0 * a + b) / 3.0, (a + 2.0 * b) / 3.0, b],
            AnimationInterpolation::CubicSpline => [
                a,
                a + read(key + 1) * (end - start) / 3.0,
                b - read(key + 2) * (end - start) / 3.0,
                b,
            ],
            AnimationInterpolation::Bezier => [a, read(key + 1), read(key + 2), b],
            _ => return Ok(None),
        };
        if !subdivide(controls, [start, end], 0, &mut samples, ctx)? {
            return Ok(None);
        }
    }
    let mut timestamps = budget.array(samples.len(), "FBX compensation timestamps")?;
    let mut values = budget.array(samples.len(), "FBX compensation scale values")?;
    for (time, value) in samples {
        ctx.check_cancelled()?;
        timestamps.push(time);
        values.push([value; 3]);
    }
    let interpolation = if interpolation == AnimationInterpolation::Step {
        interpolation
    } else {
        AnimationInterpolation::Linear
    };
    Ok(Some(AnimationChannel::new(
        channel.target.clone(),
        interpolation,
        timestamps,
        AnimationValues::Vec3(values),
    )))
}

fn subdivide(
    controls: [f64; 4],
    [start, end]: [f64; 2],
    depth: usize,
    samples: &mut Vec<(f64, f32)>,
    ctx: &ImportContext<'_>,
) -> Result<bool, ImportError> {
    ctx.check_cancelled()?;
    let [a, b, c, d] = controls;
    let (Some(left), Some(right)) = (inverse(a), inverse(d)) else {
        return Ok(false);
    };
    if a.is_sign_positive() != d.is_sign_positive() || !controls.iter().all(|v| v.is_finite()) {
        return Ok(false);
    }
    let [p, q] = [f64::from(left), f64::from(right)];
    // Bernstein coefficients bound the whole product of the scale cubic with the linear
    // reciprocal. A midpoint-only test can miss large errors in an asymmetric cubic.
    let products = [
        a * p,
        (a * q + 3.0 * b * p) / 4.0,
        (b * q + c * p) / 2.0,
        (3.0 * c * q + d * p) / 4.0,
        d * q,
    ];
    if products.into_iter().all(|x| (x - 1.0).abs() <= 8e-6) {
        push(samples, (end, right), ctx)?;
        return Ok(true);
    }
    let mid = start.midpoint(end);
    if depth == 16 || mid <= start || mid >= end {
        return Ok(false);
    }
    let ab = a.midpoint(b);
    let bc = b.midpoint(c);
    let cd = c.midpoint(d);
    let abc = ab.midpoint(bc);
    let bcd = bc.midpoint(cd);
    let center = abc.midpoint(bcd);
    Ok(
        subdivide([a, ab, abc, center], [start, mid], depth + 1, samples, ctx)?
            && subdivide([center, bcd, cd, d], [mid, end], depth + 1, samples, ctx)?,
    )
}
