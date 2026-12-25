use std::fmt;

use crate::{AnimationChannel, AnimationInterpolation, AnimationValues};

const MAX_RECONSTRUCTED_CTRL_REL_ERR: f64 = 1e-5;

/// Error returned when an [`AnimationInterpolation::Bezier`] channel cannot be lowered to
/// [`AnimationInterpolation::CubicSpline`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BezierLowerError {
    /// Timestamps are empty, non-finite, or not strictly increasing.
    InvalidTimestamps,
    /// Value storage does not match `3 * timestamps.len() * width`, or contains non-finite values.
    InvalidValues,
    /// Value layout does not support cubic spline lowering (for example [`AnimationValues::Bool`]).
    UnsupportedValueKind,
    /// A converted per-second Hermite derivative overflows finite `f32`.
    DerivativeOverflow,
    /// Narrowing per-second Hermite derivatives to `f32` would materially distort a control point
    /// (for example via underflow to zero) or collapse a nonzero quaternion curve toward zero.
    PrecisionLoss,
}

impl fmt::Display for BezierLowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTimestamps => {
                f.write_str("Bezier channel timestamps must be nonempty and strictly increasing")
            }
            Self::InvalidValues => {
                f.write_str("Bezier channel values are malformed or contain non-finite samples")
            }
            Self::UnsupportedValueKind => {
                f.write_str("Bezier channel value kind does not support CubicSpline lowering")
            }
            Self::DerivativeOverflow => {
                f.write_str("converted Hermite tangent overflows finite f32")
            }
            Self::PrecisionLoss => f.write_str(
                "converted f32 Hermite tangents lose precision or collapse a quaternion curve",
            ),
        }
    }
}

impl std::error::Error for BezierLowerError {}

/// Algebraically converts an [`AnimationInterpolation::Bezier`] channel into a
/// [`AnimationInterpolation::CubicSpline`] (Hermite) channel without resampling.
///
/// On each segment `[t_k, t_{k+1}]` of duration `dt = t_{k+1} - t_k`, the cubic Bézier
/// control points `[p0, b1, b2, p1]` satisfy the real-number identity:
/// - `out_tangent[k] = 3 * (b1 - p0) / dt`
/// - `in_tangent[k + 1] = 3 * (p1 - b2) / dt`
///
/// Returns [`BezierLowerError::PrecisionLoss`] if narrowing derivatives to `f32` underflows a
/// nonzero derivative, distorts a reconstructed control point beyond tolerance, or collapses a
/// nonzero quaternion curve segment toward zero. Non-Bézier channels are returned cloned as-is.
pub fn lower_bezier_to_cubic_spline(
    channel: &AnimationChannel,
) -> Result<AnimationChannel, BezierLowerError> {
    if channel.interpolation != AnimationInterpolation::Bezier {
        return Ok(channel.clone());
    }
    let times = &channel.timestamps;
    if times.is_empty()
        || times.iter().any(|&t| !t.is_finite() || t < 0.0)
        || times.windows(2).any(|w| w[1] <= w[0])
    {
        return Err(BezierLowerError::InvalidTimestamps);
    }

    let values = match &channel.values {
        AnimationValues::Scalar(rows) => AnimationValues::Scalar(convert_flat(times, rows, 1)?),
        AnimationValues::Vec2(rows) => AnimationValues::Vec2(convert_arrays(times, rows, false)?),
        AnimationValues::Vec3(rows) => AnimationValues::Vec3(convert_arrays(times, rows, false)?),
        AnimationValues::Vec4(rows) => AnimationValues::Vec4(convert_arrays(times, rows, false)?),
        AnimationValues::Quat(rows) => AnimationValues::Quat(convert_arrays(times, rows, true)?),
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => {
            if *target_count == 0 {
                return Err(BezierLowerError::InvalidValues);
            }
            AnimationValues::MorphWeights {
                target_count: *target_count,
                values: convert_flat(times, values, *target_count)?,
            }
        }
        _ => return Err(BezierLowerError::UnsupportedValueKind),
    };

    Ok(AnimationChannel {
        target: channel.target.clone(),
        interpolation: AnimationInterpolation::CubicSpline,
        extrapolation: channel.extrapolation,
        timestamps: channel.timestamps.clone(),
        values,
    })
}

fn checked_tangent(delta: f64, dt: f64, scale: f64) -> Result<f32, BezierLowerError> {
    let raw = 3.0 * delta / dt;
    if !raw.is_finite() {
        return Err(BezierLowerError::DerivativeOverflow);
    }
    let narrowed = raw as f32;
    if !narrowed.is_finite() {
        return Err(BezierLowerError::DerivativeOverflow);
    }
    if raw != 0.0 && narrowed == 0.0 {
        return Err(BezierLowerError::PrecisionLoss);
    }
    let reconstructed_delta = f64::from(narrowed) * dt / 3.0;
    if !reconstructed_delta.is_finite()
        || (reconstructed_delta - delta).abs() > MAX_RECONSTRUCTED_CTRL_REL_ERR * scale
    {
        return Err(BezierLowerError::PrecisionLoss);
    }
    Ok(narrowed)
}

fn convert_arrays<const N: usize>(
    times: &[f64],
    rows: &[[f32; N]],
    check_quat_nonzero: bool,
) -> Result<Vec<[f32; N]>, BezierLowerError> {
    let key_count = times.len();
    let expected = key_count
        .checked_mul(3)
        .ok_or(BezierLowerError::InvalidValues)?;
    if rows.len() != expected {
        return Err(BezierLowerError::InvalidValues);
    }
    for row in rows {
        if !row.iter().all(|v| v.is_finite()) {
            return Err(BezierLowerError::InvalidValues);
        }
    }
    let mut out = vec![[0.0_f32; N]; expected];
    for key in 0..key_count {
        out[key * 3 + 1] = rows[key * 3 + 1];
    }
    for seg in 0..key_count.saturating_sub(1) {
        let dt = times[seg + 1] - times[seg];
        let p0 = rows[seg * 3 + 1];
        let b1 = rows[seg * 3 + 2];
        let b2 = rows[(seg + 1) * 3];
        let p1 = rows[(seg + 1) * 3 + 1];
        let mut out_tan = [0.0_f32; N];
        let mut in_tan = [0.0_f32; N];
        for lane in 0..N {
            let [v0, c1, c2, v1] = [p0[lane], b1[lane], b2[lane], p1[lane]].map(f64::from);
            let scale = 1.0_f64
                .max(v0.abs())
                .max(c1.abs())
                .max(c2.abs())
                .max(v1.abs());
            out_tan[lane] = checked_tangent(c1 - v0, dt, scale)?;
            in_tan[lane] = checked_tangent(v1 - c2, dt, scale)?;
        }
        if check_quat_nonzero {
            verify_quat_segment(p0, b1, b2, p1, out_tan, in_tan, dt)?;
        }
        out[seg * 3 + 2] = out_tan;
        out[(seg + 1) * 3] = in_tan;
    }
    Ok(out)
}

fn verify_quat_segment<const N: usize>(
    p0: [f32; N],
    b1: [f32; N],
    b2: [f32; N],
    p1: [f32; N],
    out_tan: [f32; N],
    in_tan: [f32; N],
    dt: f64,
) -> Result<(), BezierLowerError> {
    for t in [0.25_f64, 0.5_f64, 0.75_f64] {
        let u = 1.0 - t;
        let [bb0, bb1, bb2, bb3] = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let [hb0, hb1, hb2, hb3] = [
            (1.0 + 2.0 * t) * u * u,
            t * u * u * dt,
            -t * t * u * dt,
            (1.0 + 2.0 * u) * t * t,
        ];
        let mut b_norm_sq = 0.0_f64;
        let mut h_norm_sq = 0.0_f64;
        for lane in 0..N {
            let bv = bb0 * f64::from(p0[lane])
                + bb1 * f64::from(b1[lane])
                + bb2 * f64::from(b2[lane])
                + bb3 * f64::from(p1[lane]);
            let hv = hb0 * f64::from(p0[lane])
                + hb1 * f64::from(out_tan[lane])
                + hb2 * f64::from(in_tan[lane])
                + hb3 * f64::from(p1[lane]);
            b_norm_sq += bv * bv;
            h_norm_sq += hv * hv;
        }
        let b_norm = b_norm_sq.sqrt();
        let h_norm = h_norm_sq.sqrt();
        if b_norm > 0.0 && (h_norm == 0.0 || !h_norm.is_finite() || h_norm < 0.5 * b_norm) {
            return Err(BezierLowerError::PrecisionLoss);
        }
    }
    Ok(())
}

fn convert_flat(times: &[f64], rows: &[f32], width: usize) -> Result<Vec<f32>, BezierLowerError> {
    let key_count = times.len();
    let key_stride = width
        .checked_mul(3)
        .ok_or(BezierLowerError::InvalidValues)?;
    let expected = key_count
        .checked_mul(key_stride)
        .ok_or(BezierLowerError::InvalidValues)?;
    if rows.len() != expected {
        return Err(BezierLowerError::InvalidValues);
    }
    if !rows.iter().all(|v| v.is_finite()) {
        return Err(BezierLowerError::InvalidValues);
    }
    let mut out = vec![0.0_f32; expected];
    for key in 0..key_count {
        let base = key * key_stride;
        out[base + width..base + 2 * width].copy_from_slice(&rows[base + width..base + 2 * width]);
    }
    for seg in 0..key_count.saturating_sub(1) {
        let dt = times[seg + 1] - times[seg];
        let b0 = seg * key_stride;
        let b1_base = (seg + 1) * key_stride;
        for lane in 0..width {
            let v0 = f64::from(rows[b0 + width + lane]);
            let c1 = f64::from(rows[b0 + 2 * width + lane]);
            let c2 = f64::from(rows[b1_base + lane]);
            let v1 = f64::from(rows[b1_base + width + lane]);
            let scale = 1.0_f64
                .max(v0.abs())
                .max(c1.abs())
                .max(c2.abs())
                .max(v1.abs());
            out[b0 + 2 * width + lane] = checked_tangent(c1 - v0, dt, scale)?;
            out[b1_base + lane] = checked_tangent(v1 - c2, dt, scale)?;
        }
    }
    Ok(out)
}
