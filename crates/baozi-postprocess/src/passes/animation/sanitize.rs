use baozi_core::{AnimationChannel, AnimationInterpolation, AnimationValues, Scene};

use super::{normalize_quat_f64, quat_dot_f64, quat_norm_f64};
use crate::{PassContext, PostProcessError, PostProcessPass, passes::topology::checkpoint};

const NAME: &str = "sanitize_animations";
const UNIT_EPS: f64 = 1e-6;

/// Direct mutation counts from [`SanitizeAnimations`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SanitizeAnimationsStats {
    /// Clips modified by sanitization.
    pub clips_modified: usize,
    /// Channels dropped because they contained no keys.
    pub channels_dropped: usize,
    /// Channels whose keys had to be sorted by timestamp.
    pub channels_reordered: usize,
    /// Keys merged because they were duplicate or within `min_key_interval_sec`.
    pub keys_merged: usize,
    /// Quaternion key samples normalized or replaced from zero/non-finite values.
    pub quaternions_normalized: usize,
    /// Consecutive quaternion key samples negated for hemisphere continuity (`dot >= 0`).
    pub hemispheres_flipped: usize,
    /// Markers clamped, dropped, sorted, or deduplicated.
    pub markers_repaired: usize,
}

/// Repairs dirty animation timelines and normalizes valid clips for downstream engines and
/// exporters.
///
/// Handles both unvalidated inputs (negative timestamps, unsorted/duplicate keys, zero
/// quaternions, stale `clip.duration`) and valid scenes (non-unit quaternions, double-cover
/// hemisphere sign flips, sub-threshold timestamps that would collide in `f32` or nanosecond
/// clocks, and unsorted/duplicate markers).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SanitizeAnimations {
    /// Shift clips containing negative key or marker times so all times are nonnegative.
    pub rebase_negative_times: bool,
    /// Minimum allowed gap in seconds between consecutive keys in one channel.
    /// Keys separated by at most this threshold are merged. Defaults to `0.0` (merge only
    /// exact duplicate timestamps while preserving distinct `f64` key times). Set to e.g.
    /// `1e-6` or `1e-9` to prevent downstream `f32` or nanosecond timestamp collisions.
    pub min_key_interval_sec: f64,
    /// Normalize all quaternion key samples to unit length.
    pub normalize_quaternions: bool,
    /// Enforce continuous quaternion hemisphere (`q[i-1].dot(q[i]) >= 0`) on non-cubic channels.
    pub align_quaternion_hemispheres: bool,
    /// Sort clip markers by `(time, name)` and remove exact duplicates.
    pub sort_and_dedup_markers: bool,
    /// Drop channels that have zero keys.
    pub drop_empty_channels: bool,
}

impl Default for SanitizeAnimations {
    fn default() -> Self {
        Self {
            rebase_negative_times: true,
            min_key_interval_sec: 0.0,
            normalize_quaternions: true,
            align_quaternion_hemispheres: true,
            sort_and_dedup_markers: true,
            drop_empty_channels: true,
        }
    }
}

impl SanitizeAnimations {
    /// Configures whether negative clip timestamps are rebased to start at `0.0`.
    #[must_use]
    pub const fn with_rebase_negative_times(mut self, value: bool) -> Self {
        self.rebase_negative_times = value;
        self
    }

    /// Sets the minimum separation between consecutive keys in seconds.
    #[must_use]
    pub const fn with_min_key_interval_sec(mut self, value: f64) -> Self {
        self.min_key_interval_sec = value;
        self
    }

    /// Configures quaternion unit-length normalization.
    #[must_use]
    pub const fn with_normalize_quaternions(mut self, value: bool) -> Self {
        self.normalize_quaternions = value;
        self
    }

    /// Configures consecutive quaternion hemisphere alignment.
    #[must_use]
    pub const fn with_align_quaternion_hemispheres(mut self, value: bool) -> Self {
        self.align_quaternion_hemispheres = value;
        self
    }

    /// Runs animation sanitization and returns mutation statistics.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<SanitizeAnimationsStats, PostProcessError> {
        ctx.check_cancelled()?;
        self.validate(scene)?;
        let mut stats = SanitizeAnimationsStats::default();

        for (clip_index, clip) in scene.animations.iter_mut().enumerate() {
            ctx.check_cancelled()?;
            let mut clip_changed = false;

            // 1. Optional clip-wide negative-time rebase to preserve cross-channel sync.
            if self.rebase_negative_times {
                let mut min_time = 0.0_f64;
                for channel in &clip.channels {
                    for &t in &channel.timestamps {
                        if !t.is_finite() {
                            return Err(PostProcessError::invalid(format!(
                                "animation clip {clip_index} contains a non-finite key timestamp"
                            )));
                        }
                        if t < min_time {
                            min_time = t;
                        }
                    }
                }
                for marker in &clip.markers {
                    if marker.time.is_finite() && marker.time < min_time {
                        min_time = marker.time;
                    }
                }
                if min_time < 0.0 {
                    let shift = -min_time;
                    for channel in &mut clip.channels {
                        for t in &mut channel.timestamps {
                            *t = (*t + shift).max(0.0);
                        }
                    }
                    for marker in &mut clip.markers {
                        if marker.time.is_finite() {
                            marker.time = (marker.time + shift).max(0.0);
                        }
                    }
                    if clip.duration.is_finite() {
                        clip.duration = (clip.duration + shift).max(0.0);
                    }
                    clip_changed = true;
                    ctx.warn(
                        NAME,
                        format!(
                            "animation clip {clip_index}: shifted negative timestamps by +{shift}s"
                        ),
                    );
                }
            }

            // 2. Sanitize each channel.
            let mut kept_channels = Vec::new();
            kept_channels.try_reserve(clip.channels.len())?;
            let mut max_key_time = 0.0_f64;

            for mut channel in clip.channels.drain(..) {
                ctx.check_cancelled()?;
                if channel.timestamps.is_empty() {
                    if self.drop_empty_channels {
                        stats.channels_dropped += 1;
                        clip_changed = true;
                        ctx.warn(
                            NAME,
                            format!("animation clip {clip_index}: dropped empty animation channel"),
                        );
                        continue;
                    }
                    kept_channels.push(channel);
                    continue;
                }
                let channel_changed =
                    sanitize_channel(&mut channel, clip_index, self, &mut stats, ctx)?;
                clip_changed |= channel_changed;
                if let Some(&last) = channel.timestamps.last() {
                    max_key_time = max_key_time.max(last);
                }
                kept_channels.push(channel);
            }
            clip.channels = kept_channels;

            // 3. Reconcile clip duration so every key timestamp fits within [0, duration].
            if !clip.duration.is_finite() || clip.duration < max_key_time {
                clip.duration = max_key_time.max(0.0);
                clip_changed = true;
            }

            // 4. Sanitize and optionally sort/dedup clip markers.
            let marker_edits = sanitize_markers(
                &mut clip.markers,
                clip.duration,
                self.sort_and_dedup_markers,
                clip_index,
                ctx,
            )?;
            if marker_edits != 0 {
                stats.markers_repaired += marker_edits;
                clip_changed = true;
            }

            stats.clips_modified += usize::from(clip_changed);
        }
        Ok(stats)
    }
}

impl PostProcessPass for SanitizeAnimations {
    fn name(&self) -> &'static str {
        NAME
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if !self.min_key_interval_sec.is_finite() || self.min_key_interval_sec < 0.0 {
            return Err(PostProcessError::invalid(
                "min_key_interval_sec must be finite and nonnegative",
            ));
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

fn sanitize_channel(
    channel: &mut AnimationChannel,
    clip_index: usize,
    cfg: &SanitizeAnimations,
    stats: &mut SanitizeAnimationsStats,
    ctx: &mut PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let stride = match channel.interpolation {
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3usize,
        AnimationInterpolation::Step
        | AnimationInterpolation::Linear
        | AnimationInterpolation::Slerp => 1usize,
        _ => return Ok(false),
    };
    let key_count = channel.timestamps.len();
    for (i, &t) in channel.timestamps.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        if !t.is_finite() || t < 0.0 {
            return Err(PostProcessError::invalid(format!(
                "animation clip {clip_index}: invalid timestamp {t}"
            )));
        }
    }
    check_value_len(&channel.values, key_count, stride)?;

    let mut changed = false;

    // Sort keys stably if timestamps are out of order.
    let needs_sort = channel.timestamps.windows(2).any(|pair| pair[0] > pair[1]);
    if needs_sort {
        let mut order: Vec<usize> = (0..key_count).collect();
        order.sort_by(|&a, &b| channel.timestamps[a].total_cmp(&channel.timestamps[b]));
        channel.timestamps = order.iter().map(|&i| channel.timestamps[i]).collect();
        reorder_values(&mut channel.values, &order, stride)?;
        stats.channels_reordered += 1;
        changed = true;
    }

    // Collapse exact duplicates and keys within min_key_interval_sec.
    let needs_merge = channel
        .timestamps
        .windows(2)
        .any(|pair| pair[1] - pair[0] <= cfg.min_key_interval_sec);
    if needs_merge {
        let mut kept_indices: Vec<usize> = Vec::new();
        kept_indices.try_reserve(key_count)?;
        let mut kept_times: Vec<f64> = Vec::new();
        kept_times.try_reserve(key_count)?;
        for (i, &t) in channel.timestamps.iter().enumerate() {
            checkpoint(Some(ctx), i)?;
            if let Some(&prev_t) = kept_times.last()
                && t - prev_t <= cfg.min_key_interval_sec
            {
                // Keep the latest value in the colliding cluster. For the final key of a
                // multi-key channel, keep the final timestamp if it remains strictly increasing.
                let last_slot = kept_indices.len() - 1;
                kept_indices[last_slot] = i;
                if i + 1 == key_count
                    && kept_times.len() >= 2
                    && t > kept_times[kept_times.len() - 2]
                {
                    kept_times[last_slot] = t;
                }
                stats.keys_merged += 1;
                continue;
            }
            kept_indices.push(i);
            kept_times.push(t);
        }
        channel.timestamps = kept_times;
        reorder_values(&mut channel.values, &kept_indices, stride)?;
        changed = true;
    }

    // Quaternion normalization and hemisphere continuity.
    if let AnimationValues::Quat(quats) = &mut channel.values {
        let sample_offset = usize::from(stride == 3);
        if cfg.normalize_quaternions {
            let mut zero_replaced = 0usize;
            for (idx, q) in quats
                .iter_mut()
                .skip(sample_offset)
                .step_by(stride)
                .enumerate()
            {
                checkpoint(Some(ctx), idx)?;
                let norm = quat_norm_f64(*q);
                if norm == 0.0 || !norm.is_finite() {
                    *q = [0.0, 0.0, 0.0, 1.0];
                    zero_replaced += 1;
                    stats.quaternions_normalized += 1;
                    changed = true;
                } else if (norm - 1.0).abs() > UNIT_EPS {
                    *q = normalize_quat_f64(*q).unwrap_or([0.0, 0.0, 0.0, 1.0]);
                    stats.quaternions_normalized += 1;
                    changed = true;
                }
            }
            if zero_replaced != 0 {
                ctx.warn(
                    NAME,
                    format!(
                        "animation clip {clip_index}: replaced {zero_replaced} zero or non-finite quaternion samples with identity"
                    ),
                );
            }
        }
        if cfg.align_quaternion_hemispheres && stride == 1 && quats.len() > 1 {
            for i in 1..quats.len() {
                checkpoint(Some(ctx), i)?;
                if quat_dot_f64(quats[i - 1], quats[i]) < 0.0 {
                    quats[i] = quats[i].map(|v| -v);
                    stats.hemispheres_flipped += 1;
                    changed = true;
                }
            }
        }
    }

    Ok(changed)
}

fn check_value_len(
    values: &AnimationValues,
    keys: usize,
    stride: usize,
) -> Result<(), PostProcessError> {
    let expected = keys
        .checked_mul(stride)
        .ok_or_else(|| PostProcessError::invalid("animation sample count overflow"))?;
    let valid = match values {
        AnimationValues::Bool(v) => stride == 1 && v.len() == keys,
        AnimationValues::Scalar(v) => v.len() == expected,
        AnimationValues::Vec2(v) => v.len() == expected,
        AnimationValues::Vec3(v) => v.len() == expected,
        AnimationValues::Vec4(v) => v.len() == expected,
        AnimationValues::Quat(v) => v.len() == expected,
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => *target_count != 0 && expected.checked_mul(*target_count) == Some(values.len()),
        _ => true,
    };
    if !valid {
        return Err(PostProcessError::invalid(
            "animation channel payload length does not match timestamps and interpolation",
        ));
    }
    Ok(())
}

fn reorder_values(
    values: &mut AnimationValues,
    indices: &[usize],
    stride: usize,
) -> Result<(), PostProcessError> {
    fn remap_slice<T: Copy>(
        src: &[T],
        indices: &[usize],
        stride: usize,
    ) -> Result<Vec<T>, PostProcessError> {
        let mut out = Vec::new();
        out.try_reserve_exact(indices.len().saturating_mul(stride))?;
        for &k in indices {
            let start = k * stride;
            out.extend_from_slice(&src[start..start + stride]);
        }
        Ok(out)
    }
    match values {
        AnimationValues::Bool(v) => *v = remap_slice(v, indices, stride)?,
        AnimationValues::Scalar(v) => *v = remap_slice(v, indices, stride)?,
        AnimationValues::Vec2(v) => *v = remap_slice(v, indices, stride)?,
        AnimationValues::Vec3(v) => *v = remap_slice(v, indices, stride)?,
        AnimationValues::Vec4(v) => *v = remap_slice(v, indices, stride)?,
        AnimationValues::Quat(v) => *v = remap_slice(v, indices, stride)?,
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => {
            *values = remap_slice(values, indices, stride * *target_count)?;
        }
        _ => {}
    }
    Ok(())
}

fn sanitize_markers(
    markers: &mut Vec<baozi_core::AnimationMarker>,
    clip_duration: f64,
    sort_and_dedup: bool,
    clip_index: usize,
    ctx: &mut PassContext<'_>,
) -> Result<usize, PostProcessError> {
    if markers.is_empty() {
        return Ok(0);
    }
    let mut repairs = 0usize;
    let mut dropped = 0usize;
    markers.retain_mut(|marker| {
        if marker.name.is_empty() || !marker.time.is_finite() {
            dropped += 1;
            return false;
        }
        let clamped_time = marker.time.clamp(0.0, clip_duration);
        if clamped_time != marker.time {
            marker.time = clamped_time;
            repairs += 1;
        }
        if let Some(dur) = marker.duration {
            if !dur.is_finite() || dur < 0.0 {
                marker.duration = None;
                repairs += 1;
            } else if marker.time + dur > clip_duration {
                marker.duration = Some((clip_duration - marker.time).max(0.0));
                repairs += 1;
            }
        }
        true
    });
    if dropped != 0 {
        repairs += dropped;
        ctx.warn(
            NAME,
            format!("animation clip {clip_index}: dropped {dropped} invalid animation markers"),
        );
    }
    if sort_and_dedup && markers.len() > 1 {
        let was_sorted = markers.windows(2).all(|pair| {
            pair[0]
                .time
                .total_cmp(&pair[1].time)
                .then_with(|| pair[0].name.cmp(&pair[1].name))
                .is_le()
        });
        if !was_sorted {
            markers.sort_by(|a, b| a.time.total_cmp(&b.time).then_with(|| a.name.cmp(&b.name)));
            repairs += 1;
        }
        let before = markers.len();
        markers.dedup_by(|b, a| {
            a.time.to_bits() == b.time.to_bits()
                && a.name == b.name
                && a.duration.map(f64::to_bits) == b.duration.map(f64::to_bits)
                && a.metadata == b.metadata
        });
        repairs += before - markers.len();
    }
    Ok(repairs)
}
