use baozi_core::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationValues,
};

use super::super::{normalize_quat_f64, quat_dot_f64, shortest_slerp_f64};
use crate::PostProcessError;

pub(super) fn slice_channel(
    channel: &AnimationChannel,
    start: f64,
    end: f64,
) -> Result<AnimationChannel, PostProcessError> {
    match channel.interpolation {
        AnimationInterpolation::Step
        | AnimationInterpolation::Linear
        | AnimationInterpolation::Slerp => slice_simple_channel(channel, start, end),
        AnimationInterpolation::CubicSpline => slice_hermite_channel(channel, start, end),
        AnimationInterpolation::Bezier => slice_bezier_channel(channel, start, end),
        other => Err(PostProcessError::invalid(format!(
            "unsupported interpolation {other:?} in split_animation_clips"
        ))),
    }
}

fn wrap_time(time: f64, first: f64, last: f64, mirrored: bool) -> f64 {
    let span = last - first;
    if span <= 0.0 {
        return first;
    }
    let period = if mirrored { span * 2.0 } else { span };
    let phase = (time - first).rem_euclid(period);
    let offset = if mirrored {
        phase.min(period - phase)
    } else {
        phase
    };
    (first + offset).clamp(first, last)
}

fn resolve_extrapolated_time(channel: &AnimationChannel, time: f64) -> f64 {
    let first = *channel.timestamps.first().unwrap_or(&0.0);
    let last = *channel.timestamps.last().unwrap_or(&0.0);
    if time >= first && time <= last {
        return time;
    }
    match channel.extrapolation {
        AnimationExtrapolation::Repeat => wrap_time(time, first, last, false),
        AnimationExtrapolation::PingPong => wrap_time(time, first, last, true),
        _ => time.clamp(first, last),
    }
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
    fn from_template(values: &AnimationValues) -> Result<Self, PostProcessError> {
        Ok(match values {
            AnimationValues::Bool(_) => Self::Bool(Vec::new()),
            AnimationValues::Scalar(_) => Self::Scalar(Vec::new()),
            AnimationValues::Vec2(_) => Self::Vec2(Vec::new()),
            AnimationValues::Vec3(_) => Self::Vec3(Vec::new()),
            AnimationValues::Vec4(_) => Self::Vec4(Vec::new()),
            AnimationValues::Quat(_) => Self::Quat(Vec::new()),
            AnimationValues::MorphWeights { target_count, .. } => Self::MorphWeights {
                target_count: *target_count,
                values: Vec::new(),
            },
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
    ) {
        let lerp_f32 = |x: f32, y: f32| (f64::from(x) + (f64::from(y) - f64::from(x)) * u) as f32;
        if interpolation == AnimationInterpolation::Step || a == b || u <= 0.0 {
            self.push_raw_key(src, a, 1);
            return;
        }
        if u >= 1.0 {
            self.push_raw_key(src, b, 1);
            return;
        }
        match (self, src) {
            (Self::Bool(dst), AnimationValues::Bool(src)) => dst.push(src[a]),
            (Self::Scalar(dst), AnimationValues::Scalar(src)) => dst.push(lerp_f32(src[a], src[b])),
            (Self::Vec2(dst), AnimationValues::Vec2(src)) => {
                dst.push(std::array::from_fn(|i| lerp_f32(src[a][i], src[b][i])));
            }
            (Self::Vec3(dst), AnimationValues::Vec3(src)) => {
                dst.push(std::array::from_fn(|i| lerp_f32(src[a][i], src[b][i])));
            }
            (Self::Vec4(dst), AnimationValues::Vec4(src)) => {
                dst.push(std::array::from_fn(|i| lerp_f32(src[a][i], src[b][i])));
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
                    dst.push(lerp_f32(src[sa + lane], src[sb + lane]));
                }
            }
            _ => unreachable!("matching payload variants"),
        }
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

fn locate_interval(timestamps: &[f64], t: f64) -> (usize, usize, f64) {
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

fn slice_simple_channel(
    channel: &AnimationChannel,
    start: f64,
    end: f64,
) -> Result<AnimationChannel, PostProcessError> {
    let duration = (end - start).max(0.0);
    let mut times = Vec::new();
    let mut payload = PayloadBuilder::from_template(&channel.values)?;

    let t_start = resolve_extrapolated_time(channel, start);
    let (sa, sb, su) = locate_interval(&channel.timestamps, t_start);
    times.push(0.0);
    payload.push_sampled_simple(&channel.values, channel.interpolation, sa, sb, su);

    if duration > 0.0 {
        for (idx, &t) in channel.timestamps.iter().enumerate() {
            if t > start && t < end {
                let rel = t - start;
                if rel > *times.last().unwrap() && rel < duration {
                    times.push(rel);
                    payload.push_raw_key(&channel.values, idx, 1);
                }
            }
        }
        let t_end = resolve_extrapolated_time(channel, end);
        let (ea, eb, eu) = locate_interval(&channel.timestamps, t_end);
        if duration > *times.last().unwrap() {
            times.push(duration);
            payload.push_sampled_simple(&channel.values, channel.interpolation, ea, eb, eu);
        }
    }

    let mut values = payload.finish();
    if let AnimationValues::Quat(quats) = &mut values
        && quats.len() > 1
    {
        for i in 1..quats.len() {
            if quat_dot_f64(quats[i - 1], quats[i]) < 0.0 {
                quats[i] = quats[i].map(|v| -v);
            }
        }
    }
    let mut out =
        AnimationChannel::new(channel.target.clone(), channel.interpolation, times, values);
    out.extrapolation = channel.extrapolation;
    Ok(out)
}

/// Evaluates a flat lane array stored as `[in_0, val_0, out_0, ...]` with `width` floats per entry.
fn hermite_eval_flat(
    flat: &[f32],
    width: usize,
    a: usize,
    b: usize,
    u: f64,
    dt: f64,
) -> (Vec<f32>, Vec<f32>) {
    let mut val = vec![0.0_f32; width];
    let mut deriv = vec![0.0_f32; width];
    let u2 = u * u;
    let one_m = 1.0 - u;
    let h00 = (1.0 + 2.0 * u) * one_m * one_m;
    let h10 = u * one_m * one_m;
    let h01 = (3.0 - 2.0 * u) * u2;
    let h11 = (u - 1.0) * u2;
    let dh00 = 6.0 * u * (u - 1.0);
    let dh10 = 3.0 * u2 - 4.0 * u + 1.0;
    let dh01 = 6.0 * u * (1.0 - u);
    let dh11 = 3.0 * u2 - 2.0 * u;

    let base_a = a * 3 * width;
    let base_b = b * 3 * width;
    for lane in 0..width {
        let p0 = f64::from(flat[base_a + width + lane]);
        let m0 = f64::from(flat[base_a + 2 * width + lane]);
        let m1 = f64::from(flat[base_b + lane]);
        let p1 = f64::from(flat[base_b + width + lane]);
        val[lane] = (h00 * p0 + h10 * dt * m0 + h01 * p1 + h11 * dt * m1) as f32;
        deriv[lane] = ((dh00 * p0 + dh01 * p1) / dt + dh10 * m0 + dh11 * m1) as f32;
    }
    (val, deriv)
}

fn flat_view(values: &AnimationValues) -> Result<(usize, Vec<f32>), PostProcessError> {
    Ok(match values {
        AnimationValues::Scalar(v) => (1, v.clone()),
        AnimationValues::Vec2(v) => (2, v.iter().flatten().copied().collect()),
        AnimationValues::Vec3(v) => (3, v.iter().flatten().copied().collect()),
        AnimationValues::Vec4(v) => (4, v.iter().flatten().copied().collect()),
        AnimationValues::Quat(v) => (4, v.iter().flatten().copied().collect()),
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => (*target_count, values.clone()),
        _ => {
            return Err(PostProcessError::invalid(
                "cubic channel requires floating-point samples",
            ));
        }
    })
}

fn unflatten(template: &AnimationValues, flat: Vec<f32>) -> AnimationValues {
    match template {
        AnimationValues::Scalar(_) => AnimationValues::Scalar(flat),
        AnimationValues::Vec2(_) => AnimationValues::Vec2(flat.as_chunks::<2>().0.to_vec()),
        AnimationValues::Vec3(_) => AnimationValues::Vec3(flat.as_chunks::<3>().0.to_vec()),
        AnimationValues::Vec4(_) => AnimationValues::Vec4(flat.as_chunks::<4>().0.to_vec()),
        AnimationValues::Quat(_) => AnimationValues::Quat(flat.as_chunks::<4>().0.to_vec()),
        AnimationValues::MorphWeights { target_count, .. } => AnimationValues::MorphWeights {
            target_count: *target_count,
            values: flat,
        },
        _ => unreachable!("flat_view validates template"),
    }
}

fn slice_hermite_channel(
    channel: &AnimationChannel,
    start: f64,
    end: f64,
) -> Result<AnimationChannel, PostProcessError> {
    let duration = (end - start).max(0.0);
    let (width, src) = flat_view(&channel.values)?;
    let is_quat = matches!(channel.values, AnimationValues::Quat(_));
    let mut times = Vec::new();
    let mut out_flat = Vec::new();

    let push_boundary =
        |time_rel: f64, t_eval: f64, times: &mut Vec<f64>, out_flat: &mut Vec<f32>| {
            let (a, b, u) = locate_interval(&channel.timestamps, t_eval);
            times.push(time_rel);
            if a == b || u == 0.0 {
                let base = a * 3 * width;
                out_flat.extend_from_slice(&src[base..base + 3 * width]);
            } else if u == 1.0 {
                let base = b * 3 * width;
                out_flat.extend_from_slice(&src[base..base + 3 * width]);
            } else {
                let dt = channel.timestamps[b] - channel.timestamps[a];
                let (mut val, deriv) = hermite_eval_flat(&src, width, a, b, u, dt);
                if is_quat && let Some(norm) = normalize_quat_f64([val[0], val[1], val[2], val[3]])
                {
                    val.copy_from_slice(&norm);
                }
                out_flat.extend_from_slice(&deriv);
                out_flat.extend_from_slice(&val);
                out_flat.extend_from_slice(&deriv);
            }
        };

    let t_start = resolve_extrapolated_time(channel, start);
    push_boundary(0.0, t_start, &mut times, &mut out_flat);

    if duration > 0.0 {
        for (idx, &t) in channel.timestamps.iter().enumerate() {
            if t > start && t < end {
                let rel = t - start;
                if rel > *times.last().unwrap() && rel < duration {
                    times.push(rel);
                    let base = idx * 3 * width;
                    out_flat.extend_from_slice(&src[base..base + 3 * width]);
                }
            }
        }
        let t_end = resolve_extrapolated_time(channel, end);
        if duration > *times.last().unwrap() {
            push_boundary(duration, t_end, &mut times, &mut out_flat);
        }
    }

    let mut out = AnimationChannel::new(
        channel.target.clone(),
        AnimationInterpolation::CubicSpline,
        times,
        unflatten(&channel.values, out_flat),
    );
    out.extrapolation = channel.extrapolation;
    Ok(out)
}

struct BezierSplit {
    q0: Vec<f32>,
    r0: Vec<f32>,
    s: Vec<f32>,
    r1: Vec<f32>,
    q2: Vec<f32>,
}

fn decasteljau_split(b0: &[f32], b1: &[f32], b2: &[f32], b3: &[f32], u: f64) -> BezierSplit {
    let width = b0.len();
    let mut q0 = vec![0.0_f32; width];
    let mut q2 = vec![0.0_f32; width];
    let mut r0 = vec![0.0_f32; width];
    let mut r1 = vec![0.0_f32; width];
    let mut s = vec![0.0_f32; width];
    let lerp = |a: f64, b: f64| a + (b - a) * u;
    for i in 0..width {
        let p0 = f64::from(b0[i]);
        let p1 = f64::from(b1[i]);
        let p2 = f64::from(b2[i]);
        let p3 = f64::from(b3[i]);
        let vq0 = lerp(p0, p1);
        let vq1 = lerp(p1, p2);
        let vq2 = lerp(p2, p3);
        let vr0 = lerp(vq0, vq1);
        let vr1 = lerp(vq1, vq2);
        let vs = lerp(vr0, vr1);
        q0[i] = vq0 as f32;
        q2[i] = vq2 as f32;
        r0[i] = vr0 as f32;
        r1[i] = vr1 as f32;
        s[i] = vs as f32;
    }
    BezierSplit { q0, r0, s, r1, q2 }
}

fn slice_bezier_channel(
    channel: &AnimationChannel,
    start: f64,
    end: f64,
) -> Result<AnimationChannel, PostProcessError> {
    let duration = (end - start).max(0.0);
    let (width, src) = flat_view(&channel.values)?;
    let is_quat = matches!(channel.values, AnimationValues::Quat(_));
    let key_slice = |k: usize, slot: usize| -> &[f32] {
        let base = (k * 3 + slot) * width;
        &src[base..base + width]
    };

    let t_start = resolve_extrapolated_time(channel, start);
    let t_end = resolve_extrapolated_time(channel, end);
    let (sa, sb, su) = locate_interval(&channel.timestamps, t_start);
    let (ea, eb, eu) = locate_interval(&channel.timestamps, t_end);

    let mut times = Vec::new();
    let mut out_flat = Vec::new();
    let norm_if_quat = |v: &mut [f32]| {
        if is_quat && let Some(n) = normalize_quat_f64([v[0], v[1], v[2], v[3]]) {
            v.copy_from_slice(&n);
        }
    };

    let single_segment_cut = sa != sb
        && sa == ea
        && sb == eb
        && t_start < t_end
        && start >= channel.timestamps[sa]
        && end <= channel.timestamps[sb];

    if duration == 0.0 {
        times.push(0.0);
        if sa == sb || su == 0.0 {
            let base = sa * 3 * width;
            out_flat.extend_from_slice(&src[base..base + 3 * width]);
        } else {
            let mut split = decasteljau_split(
                key_slice(sa, 1),
                key_slice(sa, 2),
                key_slice(sb, 0),
                key_slice(sb, 1),
                su,
            );
            norm_if_quat(&mut split.s);
            out_flat.extend_from_slice(&split.s);
            out_flat.extend_from_slice(&split.s);
            out_flat.extend_from_slice(&split.s);
        }
    } else if single_segment_cut {
        // Both cuts fall inside the exact same Bézier segment [t_sa, t_sb].
        let mut first = decasteljau_split(
            key_slice(sa, 1),
            key_slice(sa, 2),
            key_slice(sb, 0),
            key_slice(sb, 1),
            su,
        );
        let u2 = ((eu - su) / (1.0 - su)).clamp(0.0, 1.0);
        let mut second = decasteljau_split(&first.s, &first.r1, &first.q2, key_slice(sb, 1), u2);
        norm_if_quat(&mut first.s);
        norm_if_quat(&mut second.s);
        times.push(0.0);
        out_flat.extend_from_slice(&first.s);
        out_flat.extend_from_slice(&first.s);
        out_flat.extend_from_slice(&second.q0);
        times.push(duration);
        out_flat.extend_from_slice(&second.r0);
        out_flat.extend_from_slice(&second.s);
        out_flat.extend_from_slice(&second.s);
    } else {
        // Start key
        let mut next_in_override: Option<(usize, Vec<f32>)> = None;
        times.push(0.0);
        if sa == sb || su == 0.0 {
            let base = sa * 3 * width;
            out_flat.extend_from_slice(&src[base..base + 3 * width]);
        } else {
            let mut first = decasteljau_split(
                key_slice(sa, 1),
                key_slice(sa, 2),
                key_slice(sb, 0),
                key_slice(sb, 1),
                su,
            );
            norm_if_quat(&mut first.s);
            out_flat.extend_from_slice(&first.s);
            out_flat.extend_from_slice(&first.s);
            out_flat.extend_from_slice(&first.r1);
            next_in_override = Some((sb, first.q2));
        }

        // Interior keys
        for (idx, &t) in channel.timestamps.iter().enumerate() {
            if t > start && t < end {
                let rel = t - start;
                if rel > *times.last().unwrap() && rel < duration {
                    times.push(rel);
                    let base = idx * 3 * width;
                    if let Some((target_idx, ref override_in)) = next_in_override
                        && target_idx == idx
                    {
                        out_flat.extend_from_slice(override_in);
                        out_flat.extend_from_slice(&src[base + width..base + 3 * width]);
                    } else {
                        out_flat.extend_from_slice(&src[base..base + 3 * width]);
                    }
                }
            }
        }

        // End key
        if duration > *times.last().unwrap() {
            times.push(duration);
            if ea == eb || eu == 0.0 {
                let base = ea * 3 * width;
                if let Some((target_idx, ref override_in)) = next_in_override
                    && target_idx == ea
                {
                    out_flat.extend_from_slice(override_in);
                    out_flat.extend_from_slice(&src[base + width..base + 3 * width]);
                } else {
                    out_flat.extend_from_slice(&src[base..base + 3 * width]);
                }
            } else {
                let mut last = decasteljau_split(
                    key_slice(ea, 1),
                    key_slice(ea, 2),
                    key_slice(eb, 0),
                    key_slice(eb, 1),
                    eu,
                );
                if channel.timestamps[ea] >= start {
                    // Update the previous emitted key's outgoing control point to q0.
                    let prev_out_start = out_flat.len() - width;
                    out_flat[prev_out_start..].copy_from_slice(&last.q0);
                }
                norm_if_quat(&mut last.s);
                out_flat.extend_from_slice(&last.r0);
                out_flat.extend_from_slice(&last.s);
                out_flat.extend_from_slice(&last.s);
            }
        }
    }

    let mut out = AnimationChannel::new(
        channel.target.clone(),
        AnimationInterpolation::Bezier,
        times,
        unflatten(&channel.values, out_flat),
    );
    out.extrapolation = channel.extrapolation;
    Ok(out)
}
