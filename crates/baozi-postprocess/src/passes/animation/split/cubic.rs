use baozi_core::{AnimationChannel, AnimationInterpolation, AnimationValues, Quat};

use super::super::canonical_zero;
use super::curves::{SliceBounds, interior_key_range, locate_interval};
use crate::{PassContext, PostProcessError, passes::topology::checkpoint};

pub(super) fn emit_constant_cubic(
    channel: &AnimationChannel,
    key_idx: usize,
    time_rel: f64,
) -> Result<AnimationChannel, PostProcessError> {
    let width = value_width(&channel.values)?;
    let mut flat = Vec::new();
    flat.try_reserve_exact(3 * width)?;
    let val = read_cubic_slot(&channel.values, key_idx, 1, width);
    check_cubic_key_value(&channel.values, &val)?;
    match channel.interpolation {
        AnimationInterpolation::CubicSpline => {
            flat.resize(width, 0.0);
            flat.extend_from_slice(&val);
            flat.resize(3 * width, 0.0);
        }
        AnimationInterpolation::Bezier => {
            flat.extend_from_slice(&val);
            flat.extend_from_slice(&val);
            flat.extend_from_slice(&val);
        }
        other => {
            return Err(PostProcessError::invalid(format!(
                "unsupported interpolation {other:?} in split_animation_clips"
            )));
        }
    }
    let mut out = AnimationChannel::new(
        channel.target.clone(),
        channel.interpolation,
        vec![time_rel],
        unflatten(&channel.values, flat),
    );
    out.extrapolation = channel.extrapolation;
    Ok(out)
}

fn value_width(values: &AnimationValues) -> Result<usize, PostProcessError> {
    Ok(match values {
        AnimationValues::Scalar(_) => 1,
        AnimationValues::Vec2(_) => 2,
        AnimationValues::Vec3(_) => 3,
        AnimationValues::Vec4(_) | AnimationValues::Quat(_) => 4,
        AnimationValues::MorphWeights { target_count, .. } => *target_count,
        _ => {
            return Err(PostProcessError::invalid(
                "cubic channel requires floating-point samples",
            ));
        }
    })
}

fn read_cubic_slot(values: &AnimationValues, key: usize, slot: usize, width: usize) -> Vec<f32> {
    let idx = key * 3 + slot;
    match values {
        AnimationValues::Scalar(v) => vec![v[idx]],
        AnimationValues::Vec2(v) => v[idx].to_vec(),
        AnimationValues::Vec3(v) => v[idx].to_vec(),
        AnimationValues::Vec4(v) | AnimationValues::Quat(v) => v[idx].to_vec(),
        AnimationValues::MorphWeights { values: v, .. } => {
            let base = idx * width;
            v[base..base + width].to_vec()
        }
        _ => unreachable!("value_width validates cubic layout"),
    }
}

fn push_cubic_triplet(dst: &mut Vec<f32>, values: &AnimationValues, key: usize, width: usize) {
    let base_idx = key * 3;
    match values {
        AnimationValues::Scalar(v) => dst.extend_from_slice(&v[base_idx..base_idx + 3]),
        AnimationValues::Vec2(v) => {
            for item in &v[base_idx..base_idx + 3] {
                dst.extend_from_slice(item);
            }
        }
        AnimationValues::Vec3(v) => {
            for item in &v[base_idx..base_idx + 3] {
                dst.extend_from_slice(item);
            }
        }
        AnimationValues::Vec4(v) | AnimationValues::Quat(v) => {
            for item in &v[base_idx..base_idx + 3] {
                dst.extend_from_slice(item);
            }
        }
        AnimationValues::MorphWeights { values: v, .. } => {
            let base = base_idx * width;
            dst.extend_from_slice(&v[base..base + 3 * width]);
        }
        _ => unreachable!("value_width validates cubic layout"),
    }
}

fn check_finite_slice(slice: &[f32]) -> Result<(), PostProcessError> {
    if slice.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(PostProcessError::invalid(
            "sliced cubic animation sample or tangent is non-finite",
        ))
    }
}

fn check_cubic_key_value(values: &AnimationValues, val: &[f32]) -> Result<(), PostProcessError> {
    check_finite_slice(val)?;
    if matches!(values, AnimationValues::Quat(_))
        && !Quat::from_xyzw(val[0], val[1], val[2], val[3]).is_admissible_rotation()
    {
        return Err(PostProcessError::invalid(
            "sliced cubic quaternion boundary evaluated to a degenerate zero rotation",
        ));
    }
    Ok(())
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
        _ => unreachable!("value_width validates template"),
    }
}

fn hermite_eval(
    values: &AnimationValues,
    width: usize,
    a: usize,
    b: usize,
    u: f64,
    dt: f64,
) -> Result<(Vec<f32>, Vec<f32>), PostProcessError> {
    let p0s = read_cubic_slot(values, a, 1, width);
    let m0s = read_cubic_slot(values, a, 2, width);
    let m1s = read_cubic_slot(values, b, 0, width);
    let p1s = read_cubic_slot(values, b, 1, width);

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

    for lane in 0..width {
        let p0 = f64::from(p0s[lane]);
        let m0 = f64::from(m0s[lane]);
        let m1 = f64::from(m1s[lane]);
        let p1 = f64::from(p1s[lane]);
        val[lane] = (h00 * p0 + h10 * dt * m0 + h01 * p1 + h11 * dt * m1) as f32;
        deriv[lane] = ((dh00 * p0 + dh01 * p1) / dt + dh10 * m0 + dh11 * m1) as f32;
    }
    check_cubic_key_value(values, &val)?;
    check_finite_slice(&deriv)?;
    Ok((val, deriv))
}

pub(super) fn slice_hermite_channel(
    channel: &AnimationChannel,
    bounds: SliceBounds,
    ctx: &PassContext<'_>,
) -> Result<AnimationChannel, PostProcessError> {
    let width = value_width(&channel.values)?;
    let interior = interior_key_range(&channel.timestamps, bounds.eval_start, bounds.eval_end);
    let cap_keys = interior.len() + 2;
    let cap_floats = cap_keys
        .checked_mul(3)
        .and_then(|n| n.checked_mul(width))
        .ok_or_else(|| PostProcessError::invalid("cubic slice capacity overflow"))?;
    let mut times = Vec::new();
    times.try_reserve_exact(cap_keys)?;
    let mut out_flat = Vec::new();
    out_flat.try_reserve_exact(cap_floats)?;

    let push_boundary = |time_rel: f64,
                         t_eval: f64,
                         times: &mut Vec<f64>,
                         out_flat: &mut Vec<f32>|
     -> Result<(), PostProcessError> {
        let (a, b, u) = locate_interval(&channel.timestamps, t_eval);
        times.push(time_rel);
        if a == b || u == 0.0 {
            push_cubic_triplet(out_flat, &channel.values, a, width);
        } else if u == 1.0 {
            push_cubic_triplet(out_flat, &channel.values, b, width);
        } else {
            let dt = channel.timestamps[b] - channel.timestamps[a];
            // Preserve exact raw 4D polynomial value and derivative (even for Quat) so
            // componentwise Hermite evaluation before normalization matches the source curve.
            let (val, deriv) = hermite_eval(&channel.values, width, a, b, u, dt)?;
            out_flat.extend_from_slice(&deriv);
            out_flat.extend_from_slice(&val);
            out_flat.extend_from_slice(&deriv);
        }
        Ok(())
    };

    push_boundary(
        bounds.rel_start,
        bounds.eval_start,
        &mut times,
        &mut out_flat,
    )?;

    if bounds.rel_end > bounds.rel_start {
        for (step, idx) in interior.enumerate() {
            checkpoint(Some(ctx), step)?;
            let rel = canonical_zero(channel.timestamps[idx] - bounds.clip_start);
            if rel > *times.last().unwrap() && rel < bounds.rel_end {
                times.push(rel);
                push_cubic_triplet(&mut out_flat, &channel.values, idx, width);
            }
        }
        if bounds.rel_end > *times.last().unwrap() {
            push_boundary(bounds.rel_end, bounds.eval_end, &mut times, &mut out_flat)?;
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

fn decasteljau_split(
    values: &AnimationValues,
    b0: &[f32],
    b1: &[f32],
    b2: &[f32],
    b3: &[f32],
    u: f64,
) -> Result<BezierSplit, PostProcessError> {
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
    check_cubic_key_value(values, &s)?;
    check_finite_slice(&q0)?;
    check_finite_slice(&r0)?;
    check_finite_slice(&r1)?;
    check_finite_slice(&q2)?;
    Ok(BezierSplit { q0, r0, s, r1, q2 })
}

pub(super) fn slice_bezier_channel(
    channel: &AnimationChannel,
    bounds: SliceBounds,
    ctx: &PassContext<'_>,
) -> Result<AnimationChannel, PostProcessError> {
    let width = value_width(&channel.values)?;
    let interior = interior_key_range(&channel.timestamps, bounds.eval_start, bounds.eval_end);
    let cap_keys = interior.len() + 2;
    let cap_floats = cap_keys
        .checked_mul(3)
        .and_then(|n| n.checked_mul(width))
        .ok_or_else(|| PostProcessError::invalid("Bezier slice capacity overflow"))?;

    let (sa, sb, su) = locate_interval(&channel.timestamps, bounds.eval_start);
    let (ea, eb, eu) = locate_interval(&channel.timestamps, bounds.eval_end);

    let mut times = Vec::new();
    times.try_reserve_exact(cap_keys)?;
    let mut out_flat = Vec::new();
    out_flat.try_reserve_exact(cap_floats)?;

    let slot = |k: usize, s: usize| read_cubic_slot(&channel.values, k, s, width);
    let single_segment_cut =
        sa != sb && sa == ea && sb == eb && bounds.eval_start < bounds.eval_end;

    if bounds.rel_end == bounds.rel_start {
        times.push(bounds.rel_start);
        if sa == sb || su == 0.0 {
            push_cubic_triplet(&mut out_flat, &channel.values, sa, width);
        } else {
            let split = decasteljau_split(
                &channel.values,
                &slot(sa, 1),
                &slot(sa, 2),
                &slot(sb, 0),
                &slot(sb, 1),
                su,
            )?;
            out_flat.extend_from_slice(&split.s);
            out_flat.extend_from_slice(&split.s);
            out_flat.extend_from_slice(&split.s);
        }
    } else if single_segment_cut {
        // Both cuts fall inside the exact same Bézier segment [t_sa, t_sb].
        // Keep exact raw De Casteljau control points (even for Quat) to preserve the 4D polynomial.
        let first = decasteljau_split(
            &channel.values,
            &slot(sa, 1),
            &slot(sa, 2),
            &slot(sb, 0),
            &slot(sb, 1),
            su,
        )?;
        let u2 = ((eu - su) / (1.0 - su)).clamp(0.0, 1.0);
        let second = decasteljau_split(
            &channel.values,
            &first.s,
            &first.r1,
            &first.q2,
            &slot(sb, 1),
            u2,
        )?;
        times.push(bounds.rel_start);
        out_flat.extend_from_slice(&first.s);
        out_flat.extend_from_slice(&first.s);
        out_flat.extend_from_slice(&second.q0);
        times.push(bounds.rel_end);
        out_flat.extend_from_slice(&second.r0);
        out_flat.extend_from_slice(&second.s);
        out_flat.extend_from_slice(&second.s);
    } else {
        // Start key
        let mut next_in_override: Option<(usize, Vec<f32>)> = None;
        times.push(bounds.rel_start);
        if sa == sb || su == 0.0 {
            push_cubic_triplet(&mut out_flat, &channel.values, sa, width);
        } else {
            let first = decasteljau_split(
                &channel.values,
                &slot(sa, 1),
                &slot(sa, 2),
                &slot(sb, 0),
                &slot(sb, 1),
                su,
            )?;
            out_flat.extend_from_slice(&first.s);
            out_flat.extend_from_slice(&first.s);
            out_flat.extend_from_slice(&first.r1);
            next_in_override = Some((sb, first.q2));
        }

        // Interior keys
        for (step, idx) in interior.enumerate() {
            checkpoint(Some(ctx), step)?;
            let rel = canonical_zero(channel.timestamps[idx] - bounds.clip_start);
            if rel > *times.last().unwrap() && rel < bounds.rel_end {
                times.push(rel);
                if let Some((target_idx, ref override_in)) = next_in_override
                    && target_idx == idx
                {
                    out_flat.extend_from_slice(override_in);
                    out_flat.extend_from_slice(&slot(idx, 1));
                    out_flat.extend_from_slice(&slot(idx, 2));
                } else {
                    push_cubic_triplet(&mut out_flat, &channel.values, idx, width);
                }
            }
        }

        // End key
        if bounds.rel_end > *times.last().unwrap() {
            times.push(bounds.rel_end);
            if ea == eb || eu == 0.0 {
                if let Some((target_idx, ref override_in)) = next_in_override
                    && target_idx == ea
                {
                    out_flat.extend_from_slice(override_in);
                    out_flat.extend_from_slice(&slot(ea, 1));
                    out_flat.extend_from_slice(&slot(ea, 2));
                } else {
                    push_cubic_triplet(&mut out_flat, &channel.values, ea, width);
                }
            } else {
                let last = decasteljau_split(
                    &channel.values,
                    &slot(ea, 1),
                    &slot(ea, 2),
                    &slot(eb, 0),
                    &slot(eb, 1),
                    eu,
                )?;
                let prev_out_start = out_flat.len() - width;
                out_flat[prev_out_start..].copy_from_slice(&last.q0);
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
