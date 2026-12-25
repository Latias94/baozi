use baozi_core::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, GltfAnimationPointer,
};

use super::super::{align_quaternion_hemispheres, canonical_zero, shortest_slerp_f64};
use super::cubic::{emit_constant_cubic, slice_bezier_channel, slice_hermite_channel};
use crate::{PassContext, PostProcessError, passes::topology::checkpoint};

pub(super) fn slice_channel(
    channel: &AnimationChannel,
    start: f64,
    end: f64,
    ctx: &PassContext<'_>,
) -> Result<Option<AnimationChannel>, PostProcessError> {
    validate_source_channel(channel, ctx)?;
    let first = channel.timestamps[0];
    let last = *channel
        .timestamps
        .last()
        .expect("validated nonempty channel");
    let duration = canonical_zero((end - start).max(0.0));

    // Handle channel-range vs cut-range extrapolation faithfully without inventing tangent drift.
    let (eff_start_raw, eff_end_raw) = match channel.extrapolation {
        AnimationExtrapolation::Clamp => {
            if end <= first {
                return Ok(Some(emit_constant_key(channel, 0, 0.0)?));
            }
            if start >= last {
                let last_idx = channel.timestamps.len() - 1;
                return Ok(Some(emit_constant_key(channel, last_idx, 0.0)?));
            }
            (start.max(first), end.min(last))
        }
        AnimationExtrapolation::SourceDefault => {
            if end < first || start > last {
                return Ok(None);
            }
            if end == first {
                return Ok(Some(emit_constant_key(
                    channel,
                    0,
                    canonical_zero((first - start).clamp(0.0, duration)),
                )?));
            }
            if start == last {
                let last_idx = channel.timestamps.len() - 1;
                return Ok(Some(emit_constant_key(channel, last_idx, 0.0)?));
            }
            (start.max(first), end.min(last))
        }
        AnimationExtrapolation::Linear => {
            if channel.timestamps.len() == 1
                || channel.interpolation == AnimationInterpolation::Step
            {
                if end <= first {
                    return Ok(Some(emit_constant_key(channel, 0, 0.0)?));
                }
                if start >= last {
                    let last_idx = channel.timestamps.len() - 1;
                    return Ok(Some(emit_constant_key(channel, last_idx, 0.0)?));
                }
                (start.max(first), end.min(last))
            } else if start < first || end > last {
                return Err(PostProcessError::invalid(
                    "split_animation_clips cannot slice a Linear-extrapolating channel outside its authored keyframe range",
                ));
            } else {
                (start, end)
            }
        }
        AnimationExtrapolation::Repeat | AnimationExtrapolation::PingPong => {
            if channel.timestamps.len() == 1 {
                return Ok(Some(emit_constant_key(channel, 0, 0.0)?));
            }
            if start < first || end > last {
                return Err(PostProcessError::invalid(
                    "split_animation_clips cannot slice a Repeat/PingPong channel outside its authored keyframe range",
                ));
            }
            (start, end)
        }
        other => {
            return Err(PostProcessError::invalid(format!(
                "unsupported extrapolation {other:?} in split_animation_clips"
            )));
        }
    };

    // For f32-sourced timelines (such as glTF), snap decimal cut boundaries that land within
    // single-precision equality of an authored key so narrowing to f32 never collides keys.
    let all_f32 = channel.timestamps.iter().all(|&t| f64::from(t as f32) == t);
    let eval_start = snap_f32_boundary(&channel.timestamps, eff_start_raw, all_f32);
    let eval_end = snap_f32_boundary(&channel.timestamps, eff_end_raw, all_f32).max(eval_start);
    let rel_start = canonical_zero((eff_start_raw - start).clamp(0.0, duration));
    let rel_end = canonical_zero((eff_end_raw - start).clamp(rel_start, duration));
    if eval_start == eval_end {
        let (k, k2, _) = locate_interval(&channel.timestamps, eval_start);
        if k == k2 {
            return Ok(Some(emit_constant_key(channel, k, rel_start)?));
        }
    }

    let bounds = SliceBounds {
        eval_start,
        eval_end,
        rel_start,
        rel_end,
        clip_start: start,
    };

    let sliced = match channel.interpolation {
        AnimationInterpolation::Step
        | AnimationInterpolation::Linear
        | AnimationInterpolation::Slerp => slice_simple_channel(channel, bounds, ctx)?,
        AnimationInterpolation::CubicSpline => slice_hermite_channel(channel, bounds, ctx)?,
        AnimationInterpolation::Bezier => slice_bezier_channel(channel, bounds, ctx)?,
        other => {
            return Err(PostProcessError::invalid(format!(
                "unsupported interpolation {other:?} in split_animation_clips"
            )));
        }
    };
    validate_emitted_pointer_values(&sliced)?;
    Ok(Some(sliced))
}

#[derive(Clone, Copy)]
pub(super) struct SliceBounds {
    pub(super) eval_start: f64,
    pub(super) eval_end: f64,
    pub(super) rel_start: f64,
    pub(super) rel_end: f64,
    pub(super) clip_start: f64,
}

fn validate_source_channel(
    channel: &AnimationChannel,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let keys = channel.timestamps.len();
    if keys == 0 {
        return Err(PostProcessError::invalid(
            "split_animation_clips encountered an empty animation channel",
        ));
    }
    let stride = match channel.interpolation {
        AnimationInterpolation::Step
        | AnimationInterpolation::Linear
        | AnimationInterpolation::Slerp => 1usize,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3usize,
        other => {
            return Err(PostProcessError::invalid(format!(
                "unsupported interpolation {other:?} in split_animation_clips"
            )));
        }
    };
    let mut prev = f64::NEG_INFINITY;
    for (idx, &t) in channel.timestamps.iter().enumerate() {
        checkpoint(Some(ctx), idx)?;
        if !t.is_finite() || t <= prev {
            return Err(PostProcessError::invalid(
                "split_animation_clips requires finite strictly increasing timestamps",
            ));
        }
        prev = t;
    }
    let expected = keys
        .checked_mul(stride)
        .ok_or_else(|| PostProcessError::invalid("animation sample count overflow"))?;
    let ok = match &channel.values {
        AnimationValues::Bool(v) => {
            channel.interpolation == AnimationInterpolation::Step && v.len() == keys
        }
        AnimationValues::Scalar(v) => v.len() == expected,
        AnimationValues::Vec2(v) => v.len() == expected,
        AnimationValues::Vec3(v) => v.len() == expected,
        AnimationValues::Vec4(v) => v.len() == expected,
        AnimationValues::Quat(v) => v.len() == expected,
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => *target_count != 0 && expected.checked_mul(*target_count) == Some(values.len()),
        _ => false,
    };
    if !ok {
        return Err(PostProcessError::invalid(
            "split_animation_clips channel payload length does not match timestamps",
        ));
    }
    Ok(())
}

fn snap_f32_boundary(timestamps: &[f64], boundary: f64, all_f32: bool) -> f64 {
    if !all_f32 {
        return boundary;
    }
    let b32 = boundary as f32;
    let idx = timestamps.partition_point(|&t| t < boundary);
    for cand in [idx.checked_sub(1), Some(idx)].into_iter().flatten() {
        if let Some(&t) = timestamps.get(cand)
            && t as f32 == b32
        {
            return t;
        }
    }
    boundary
}

fn emit_constant_key(
    channel: &AnimationChannel,
    key_idx: usize,
    time_rel: f64,
) -> Result<AnimationChannel, PostProcessError> {
    match channel.interpolation {
        AnimationInterpolation::Step
        | AnimationInterpolation::Linear
        | AnimationInterpolation::Slerp => {
            let mut payload = PayloadBuilder::from_template(&channel.values, 1)?;
            payload.push_raw_key(&channel.values, key_idx, 1);
            let mut out = AnimationChannel::new(
                channel.target.clone(),
                channel.interpolation,
                vec![time_rel],
                payload.finish(),
            );
            out.extrapolation = channel.extrapolation;
            Ok(out)
        }
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => {
            emit_constant_cubic(channel, key_idx, time_rel)
        }
        other => Err(PostProcessError::invalid(format!(
            "unsupported interpolation {other:?} in split_animation_clips"
        ))),
    }
}

fn validate_emitted_pointer_values(channel: &AnimationChannel) -> Result<(), PostProcessError> {
    let AnimationTarget::Pointer(path) = &channel.target else {
        return Ok(());
    };
    let Some(pointer) = GltfAnimationPointer::parse(path) else {
        return Ok(());
    };
    let cubic = matches!(
        channel.interpolation,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
    );
    let stride = if cubic { 3 } else { 1 };
    let offset = usize::from(cubic);
    let check_slice = |vals: &[f32]| -> Result<(), PostProcessError> {
        if !pointer.accepts_animated_value(vals) {
            return Err(PostProcessError::invalid(format!(
                "sliced key value {vals:?} falls outside valid range for animation pointer {path:?}"
            )));
        }
        Ok(())
    };
    match &channel.values {
        AnimationValues::Scalar(v) => {
            for s in v.iter().skip(offset).step_by(stride) {
                check_slice(&[*s])?;
            }
        }
        AnimationValues::Vec2(v) => {
            for s in v.iter().skip(offset).step_by(stride) {
                check_slice(s)?;
            }
        }
        AnimationValues::Vec3(v) => {
            for s in v.iter().skip(offset).step_by(stride) {
                check_slice(s)?;
            }
        }
        AnimationValues::Vec4(v) => {
            for s in v.iter().skip(offset).step_by(stride) {
                check_slice(s)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Clone)]
enum PayloadBuilder {
    Bool(Vec<bool>),
    Scalar(Vec<f32>),
    Vec2(Vec<[f32; 2]>),
    Vec3(Vec<[f32; 3]>),
    Vec4(Vec<[f32; 4]>),
    Quat(Vec<[f32; 4]>),
    MorphWeights {
        target_count: usize,
        values: Vec<f32>,
    },
}

impl PayloadBuilder {
    fn from_template(values: &AnimationValues, cap_keys: usize) -> Result<Self, PostProcessError> {
        Ok(match values {
            AnimationValues::Bool(_) => {
                let mut v = Vec::new();
                v.try_reserve_exact(cap_keys)?;
                Self::Bool(v)
            }
            AnimationValues::Scalar(_) => {
                let mut v = Vec::new();
                v.try_reserve_exact(cap_keys)?;
                Self::Scalar(v)
            }
            AnimationValues::Vec2(_) => {
                let mut v = Vec::new();
                v.try_reserve_exact(cap_keys)?;
                Self::Vec2(v)
            }
            AnimationValues::Vec3(_) => {
                let mut v = Vec::new();
                v.try_reserve_exact(cap_keys)?;
                Self::Vec3(v)
            }
            AnimationValues::Vec4(_) => {
                let mut v = Vec::new();
                v.try_reserve_exact(cap_keys)?;
                Self::Vec4(v)
            }
            AnimationValues::Quat(_) => {
                let mut v = Vec::new();
                v.try_reserve_exact(cap_keys)?;
                Self::Quat(v)
            }
            AnimationValues::MorphWeights { target_count, .. } => {
                let mut v = Vec::new();
                let cap = cap_keys
                    .checked_mul(*target_count)
                    .ok_or_else(|| PostProcessError::invalid("morph weight slice overflow"))?;
                v.try_reserve_exact(cap)?;
                Self::MorphWeights {
                    target_count: *target_count,
                    values: v,
                }
            }
            _ => {
                return Err(PostProcessError::invalid(
                    "unsupported animation value layout in split_animation_clips",
                ));
            }
        })
    }

    fn push_raw_key(&mut self, src: &AnimationValues, key_idx: usize, stride: usize) {
        let base = key_idx * stride;
        match (self, src) {
            (Self::Bool(dst), AnimationValues::Bool(src)) => {
                dst.extend_from_slice(&src[base..base + stride]);
            }
            (Self::Scalar(dst), AnimationValues::Scalar(src)) => {
                dst.extend_from_slice(&src[base..base + stride]);
            }
            (Self::Vec2(dst), AnimationValues::Vec2(src)) => {
                dst.extend_from_slice(&src[base..base + stride]);
            }
            (Self::Vec3(dst), AnimationValues::Vec3(src)) => {
                dst.extend_from_slice(&src[base..base + stride]);
            }
            (Self::Vec4(dst), AnimationValues::Vec4(src)) => {
                dst.extend_from_slice(&src[base..base + stride]);
            }
            (Self::Quat(dst), AnimationValues::Quat(src)) => {
                dst.extend_from_slice(&src[base..base + stride]);
            }
            (
                Self::MorphWeights {
                    target_count,
                    values: dst,
                },
                AnimationValues::MorphWeights { values: src, .. },
            ) => {
                let start = base * *target_count;
                let len = stride * *target_count;
                dst.extend_from_slice(&src[start..start + len]);
            }
            _ => unreachable!("matching payload variants"),
        }
    }

    fn push_sampled_simple(
        &mut self,
        src: &AnimationValues,
        interpolation: AnimationInterpolation,
        a: usize,
        b: usize,
        u: f64,
    ) -> Result<(), PostProcessError> {
        let lerp_f32 = |x: f32, y: f32| -> Result<f32, PostProcessError> {
            let out = (f64::from(x) + (f64::from(y) - f64::from(x)) * u) as f32;
            out.is_finite()
                .then_some(out)
                .ok_or_else(|| PostProcessError::invalid("sliced animation sample is non-finite"))
        };
        if interpolation == AnimationInterpolation::Step || a == b || u <= 0.0 {
            self.push_raw_key(src, a, 1);
            return Ok(());
        }
        if u >= 1.0 {
            self.push_raw_key(src, b, 1);
            return Ok(());
        }
        match (self, src) {
            (Self::Bool(dst), AnimationValues::Bool(src)) => dst.push(src[a]),
            (Self::Scalar(dst), AnimationValues::Scalar(src)) => {
                dst.push(lerp_f32(src[a], src[b])?)
            }
            (Self::Vec2(dst), AnimationValues::Vec2(src)) => {
                dst.push([
                    lerp_f32(src[a][0], src[b][0])?,
                    lerp_f32(src[a][1], src[b][1])?,
                ]);
            }
            (Self::Vec3(dst), AnimationValues::Vec3(src)) => {
                dst.push([
                    lerp_f32(src[a][0], src[b][0])?,
                    lerp_f32(src[a][1], src[b][1])?,
                    lerp_f32(src[a][2], src[b][2])?,
                ]);
            }
            (Self::Vec4(dst), AnimationValues::Vec4(src)) => {
                dst.push([
                    lerp_f32(src[a][0], src[b][0])?,
                    lerp_f32(src[a][1], src[b][1])?,
                    lerp_f32(src[a][2], src[b][2])?,
                    lerp_f32(src[a][3], src[b][3])?,
                ]);
            }
            (Self::Quat(dst), AnimationValues::Quat(src)) => {
                dst.push(shortest_slerp_f64(src[a], src[b], u));
            }
            (
                Self::MorphWeights {
                    target_count,
                    values: dst,
                },
                AnimationValues::MorphWeights { values: src, .. },
            ) => {
                let sa = a * *target_count;
                let sb = b * *target_count;
                for lane in 0..*target_count {
                    dst.push(lerp_f32(src[sa + lane], src[sb + lane])?);
                }
            }
            _ => unreachable!("matching payload variants"),
        }
        Ok(())
    }

    fn finish(self) -> AnimationValues {
        match self {
            Self::Bool(v) => AnimationValues::Bool(v),
            Self::Scalar(v) => AnimationValues::Scalar(v),
            Self::Vec2(v) => AnimationValues::Vec2(v),
            Self::Vec3(v) => AnimationValues::Vec3(v),
            Self::Vec4(v) => AnimationValues::Vec4(v),
            Self::Quat(v) => AnimationValues::Quat(v),
            Self::MorphWeights {
                target_count,
                values,
            } => AnimationValues::MorphWeights {
                target_count,
                values,
            },
        }
    }
}

pub(super) fn locate_interval(timestamps: &[f64], t: f64) -> (usize, usize, f64) {
    let last = timestamps.len() - 1;
    if t <= timestamps[0] {
        return (0, 0, 0.0);
    }
    if t >= timestamps[last] {
        return (last, last, 0.0);
    }
    let right = timestamps.partition_point(|&key| key <= t);
    let left = right - 1;
    if timestamps[left] == t {
        return (left, left, 0.0);
    }
    let dt = timestamps[right] - timestamps[left];
    let u = if dt > 0.0 {
        ((t - timestamps[left]) / dt).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (left, right, u)
}

pub(super) fn interior_key_range(
    timestamps: &[f64],
    eval_start: f64,
    eval_end: f64,
) -> std::ops::Range<usize> {
    let lo = timestamps.partition_point(|&t| t <= eval_start);
    let hi = timestamps.partition_point(|&t| t < eval_end);
    lo..hi.max(lo)
}

fn slice_simple_channel(
    channel: &AnimationChannel,
    bounds: SliceBounds,
    ctx: &PassContext<'_>,
) -> Result<AnimationChannel, PostProcessError> {
    let interior = interior_key_range(&channel.timestamps, bounds.eval_start, bounds.eval_end);
    let cap = interior.len() + 2;
    let mut times = Vec::new();
    times.try_reserve_exact(cap)?;
    let mut payload = PayloadBuilder::from_template(&channel.values, cap)?;

    let (sa, sb, su) = locate_interval(&channel.timestamps, bounds.eval_start);
    times.push(bounds.rel_start);
    payload.push_sampled_simple(&channel.values, channel.interpolation, sa, sb, su)?;

    if bounds.rel_end > bounds.rel_start {
        for (step, idx) in interior.enumerate() {
            checkpoint(Some(ctx), step)?;
            let rel = canonical_zero(channel.timestamps[idx] - bounds.clip_start);
            if rel > *times.last().unwrap() && rel < bounds.rel_end {
                times.push(rel);
                payload.push_raw_key(&channel.values, idx, 1);
            }
        }
        let (ea, eb, eu) = locate_interval(&channel.timestamps, bounds.eval_end);
        if bounds.rel_end > *times.last().unwrap() {
            times.push(bounds.rel_end);
            payload.push_sampled_simple(&channel.values, channel.interpolation, ea, eb, eu)?;
        }
    }

    let mut values = payload.finish();
    if let AnimationValues::Quat(quats) = &mut values {
        align_quaternion_hemispheres(quats);
    }
    let mut out =
        AnimationChannel::new(channel.target.clone(), channel.interpolation, times, values);
    out.extrapolation = channel.extrapolation;
    Ok(out)
}
