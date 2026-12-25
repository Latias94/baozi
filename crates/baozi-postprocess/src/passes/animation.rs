mod bake_euler;
mod markers;
mod sanitize;
mod split;

pub use bake_euler::{BakeEulerRotations, BakeEulerRotationsStats};
pub use sanitize::{SanitizeAnimations, SanitizeAnimationsStats};
pub use split::{ClipSelector, ClipSplitSpec, SplitAnimationClips, SplitAnimationClipsStats};

pub(super) fn unit_quat_f64(parts: [f32; 4]) -> Option<[f64; 4]> {
    let parts = parts.map(f64::from);
    if !parts.into_iter().all(f64::is_finite) {
        return None;
    }
    let largest = parts.into_iter().map(f64::abs).fold(0.0, f64::max);
    if largest == 0.0 {
        return None;
    }
    let scaled = parts.map(|p| p / largest);
    let len = scaled.into_iter().map(|p| p * p).sum::<f64>().sqrt();
    if len == 0.0 || !len.is_finite() {
        return None;
    }
    let out = scaled.map(|p| p / len);
    out.into_iter().all(f64::is_finite).then_some(out)
}

pub(super) fn normalize_quat_f64(parts: [f32; 4]) -> Option<[f32; 4]> {
    let unit = unit_quat_f64(parts)?;
    let out = unit.map(|p| p as f32);
    out.into_iter().all(f32::is_finite).then_some(out)
}

pub(super) fn quat_dot_f64_raw(a: [f64; 4], b: [f64; 4]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(super) fn quat_norm_f64(q: [f32; 4]) -> f64 {
    let parts = q.map(f64::from);
    let largest = parts.into_iter().map(f64::abs).fold(0.0, f64::max);
    if largest == 0.0 {
        return 0.0;
    }
    let scaled = parts.map(|p| p / largest);
    scaled.into_iter().map(|p| p * p).sum::<f64>().sqrt() * largest
}

/// Enforces continuous hemisphere signs (`dot >= 0`) on non-cubic quaternion tracks while
/// preserving exact and near-180° arcs (`dot == 0` inherits the cumulative flip state, and all
/// dot products are evaluated on original `f64` unit vectors matching `baozi-eval`).
pub(super) fn align_quaternion_hemispheres(quats: &mut [[f32; 4]]) -> usize {
    if quats.len() <= 1 {
        return 0;
    }
    let mut flipped = 0usize;
    let mut prev_orig = unit_quat_f64(quats[0]);
    let mut cumulative_flip = false;
    for q in quats.iter_mut().skip(1) {
        let cur_orig = unit_quat_f64(*q);
        if let (Some(a), Some(b)) = (prev_orig, cur_orig) {
            if quat_dot_f64_raw(a, b) < 0.0 {
                cumulative_flip = !cumulative_flip;
            }
            if cumulative_flip {
                *q = q.map(|v| -v);
                flipped += 1;
            }
        }
        prev_orig = cur_orig;
    }
    flipped
}

/// Canonicalizes `-0.0` to `+0.0`.
pub(super) fn canonical_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Clamps a marker duration so `start + duration <= max_end` holds strictly in IEEE 754 `f64`
/// (guarding against 1-ULP rounding overshoot such as `0.04 + 0.07 > 0.11`).
pub(super) fn clamp_marker_duration(start: f64, raw_duration: f64, max_end: f64) -> f64 {
    let mut dur = canonical_zero(raw_duration.max(0.0).min((max_end - start).max(0.0)));
    while dur > 0.0 && start + dur > max_end {
        dur = f64::from_bits(dur.to_bits() - 1);
    }
    canonical_zero(dur)
}

pub(super) fn shortest_slerp_f64(from: [f32; 4], to: [f32; 4], factor: f64) -> [f32; 4] {
    let from = unit_quat_f64(from).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let mut to = unit_quat_f64(to).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    if quat_dot_f64_raw(from, to) < 0.0 {
        to = to.map(|p| -p);
    }
    let delta: [f64; 4] = std::array::from_fn(|i| to[i] - from[i]);
    let chord_sq: f64 = delta.into_iter().map(|d| d * d).sum();
    if chord_sq == 0.0 {
        return from.map(|p| p as f32);
    }
    let angle = 2.0 * (0.5 * chord_sq.sqrt()).asin();
    let blended = if angle <= 1e-7 {
        std::array::from_fn(|i| from[i] + delta[i] * factor)
    } else {
        let (sin, cos) = (factor * angle).sin_cos();
        let ratio = sin / angle.sin();
        std::array::from_fn(|i| from[i] * cos + (delta[i] + from[i] * (0.5 * chord_sq)) * ratio)
    };
    let len = blended.into_iter().map(|p| p * p).sum::<f64>().sqrt();
    if len == 0.0 || !len.is_finite() {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        blended.map(|p| (p / len) as f32)
    }
}
