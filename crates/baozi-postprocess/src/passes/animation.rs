mod bake_euler;
mod sanitize;
mod split;

pub use bake_euler::{BakeEulerRotations, BakeEulerRotationsStats};
pub use sanitize::{SanitizeAnimations, SanitizeAnimationsStats};
pub use split::{ClipSelector, ClipSplitSpec, SplitAnimationClips, SplitAnimationClipsStats};

pub(super) fn normalize_quat_f64(parts: [f32; 4]) -> Option<[f32; 4]> {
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
    let out = scaled.map(|p| (p / len) as f32);
    out.into_iter().all(f32::is_finite).then_some(out)
}

pub(super) fn quat_dot_f64(a: [f32; 4], b: [f32; 4]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| f64::from(x) * f64::from(y))
        .sum()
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

pub(super) fn shortest_slerp_f64(from: [f32; 4], to: [f32; 4], factor: f64) -> [f32; 4] {
    let from = normalize_quat_f64(from)
        .unwrap_or([0.0, 0.0, 0.0, 1.0])
        .map(f64::from);
    let mut to = normalize_quat_f64(to)
        .unwrap_or([0.0, 0.0, 0.0, 1.0])
        .map(f64::from);
    let dot: f64 = from.into_iter().zip(to).map(|(a, b)| a * b).sum();
    if dot < 0.0 {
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
